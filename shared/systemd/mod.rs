use crate::launcher_logs::{Level, Run, Source, Stream};
use crate::config::SshRemoteHost;
use crate::remote::{build_ssh_command, build_ssh_pipe_command, shell_quote, validate_password_line};
#[cfg(any(not(windows), test))]
use std::fs;
use std::path::PathBuf;
use std::process::Command;

mod services;
mod units;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows_services;

pub use services::*;
pub use units::*;
#[cfg(windows)]
pub use windows_services::*;

pub fn needs_sudo_password(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    [
        "sudo authentication required",
        "a password is required",
        "no password was provided",
        "incorrect password",
        "authentication failure",
        "sorry, try again",
        "interactive authentication required",
        "a terminal is required",
        "no tty present",
    ]
    .iter()
    .any(|pattern| error.contains(pattern))
}

fn checked_output(output: std::process::Output, context: &str) -> Result<String, String> {
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = if !stderr.trim().is_empty() {
        stderr.trim()
    } else {
        stdout.trim()
    };
    let error = if detail.is_empty() {
        format!("{} failed (exit {:?})", context, output.status.code())
    } else {
        format!("{}: {}", context, detail)
    };
    if needs_sudo_password(&error) {
        Err(format!("Sudo authentication required. {}", error))
    } else {
        Err(error)
    }
}

const SERVICE_OUTPUT_LIMIT: usize = 2 * 1024 * 1024;

fn read_service_output(mut source: impl std::io::Read, limit: usize) -> std::io::Result<(Vec<u8>, bool)> {
    use std::io::Read;

    let mut output = Vec::new();
    source.by_ref().take(limit as u64).read_to_end(&mut output)?;
    let mut extra = [0];
    let exceeded = source.read(&mut extra)? != 0;
    if exceeded {
        // Drain excess bytes so the subprocess can finish without blocking on a full pipe.
        std::io::copy(&mut source, &mut std::io::sink())?;
    }
    Ok((output, exceeded))
}

fn run_command(command: Command, password: Option<&str>, host: Option<&SshRemoteHost>) -> Result<String, String> {
    checked_output(read_command(command, password, host)?, "Service command")
}

fn read_command(mut command: Command, password: Option<&str>, host: Option<&SshRemoteHost>) -> Result<std::process::Output, String> {
    use std::io::Write;
    command
        .env("LC_ALL", "C")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    command.stdin(if password.is_some() {
        std::process::Stdio::piped()
    } else {
        std::process::Stdio::null()
    });
    let run = match host {
        Some(host) => {
            let run = Run::remote(&command, Source::ServiceManager, &host.id, Some(&host.name));
            crate::ssh_credentials::redact_host_secret(&run, &host);
            run
        }
        None => Run::new(&command, Source::ServiceManager, None),
    };
    if let Some(password) = password {
        run.redact_secret(password);
    }
    let mut child = crate::service::spawn_logged(&mut command, &run)
        .map_err(|error| format!("Could not start service command: {}", error))?;
    if let Some(password) = password {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = writeln!(stdin, "{}", password);
        }
    }
    let stdout = child.stdout.take().expect("piped service stdout");
    let stderr = child.stderr.take().expect("piped service stderr");
    let (stdout, stderr) = std::thread::scope(|scope| {
        let stdout = crate::service::LoggedReader::new(stdout, run.clone(), Stream::Stdout);
        let stderr = crate::service::LoggedReader::new(stderr, run.clone(), Stream::Stderr);
        let stdout = scope.spawn(move || read_service_output(stdout, SERVICE_OUTPUT_LIMIT));
        let stderr = read_service_output(stderr, SERVICE_OUTPUT_LIMIT);
        (stdout.join().expect("service output reader"), stderr)
    });
    let result = child.wait();
    run.finish(result.as_ref().ok().copied(), false);
    let status = result.map_err(|error| {
        run.event(Level::Error, error.to_string());
        error.to_string()
    })?;
    let (stdout, stdout_exceeded) = stdout.map_err(|error| error.to_string())?;
    let (stderr, stderr_exceeded) = stderr.map_err(|error| error.to_string())?;
    if stdout_exceeded || stderr_exceeded {
        return Err("Service command output exceeded the 2 MiB limit.".into());
    }
    Ok(std::process::Output { status, stdout, stderr })
}

#[cfg(not(windows))]
pub(crate) fn run_local(
    program: &str,
    args: &[&str],
    privileged: bool,
    password: Option<&str>,
) -> Result<String, String> {
    let password = password.filter(|password| !password.is_empty());
    #[cfg(unix)]
    let is_root = unsafe { libc::geteuid() == 0 };
    #[cfg(not(unix))]
    let is_root = false;
    let mut command;
    if privileged && !is_root {
        command = Command::new("sudo");
        if password.is_some() {
            command.args(["-S", "-p", ""]);
        } else {
            command.arg("-n");
        }
        command.arg("--").arg(program).args(args);
    } else {
        command = Command::new(program);
        command.args(args);
    }
    run_command(
        command,
        if privileged && !is_root {
            password
        } else {
            None
        },
        None,
    )
}

#[cfg(not(windows))]
fn local_systemctl(
    user_mode: bool,
    args: &[&str],
    password: Option<&str>,
) -> Result<String, String> {
    let mut all_args = vec!["--no-ask-password", "--no-pager"];
    if user_mode {
        all_args.push("--user");
    }
    all_args.extend_from_slice(args);
    run_local("systemctl", &all_args, !user_mode, password)
}

pub(crate) fn remote_script(
    host: &SshRemoteHost,
    script: &str,
    user_mode: bool,
    privileged: bool,
    password: Option<&str>,
) -> Result<String, String> {
    // SSH does not normally initialize the user's systemd bus environment.
    let bus = if user_mode {
        "uid=$(id -u); export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$uid}; export DBUS_SESSION_BUS_ADDRESS=${DBUS_SESSION_BUS_ADDRESS:-unix:path=$XDG_RUNTIME_DIR/bus}; "
    } else {
        ""
    };
    let script = format!("export LC_ALL=C; {}{}", bus, script);
    let password = password.filter(|value| privileged && !value.is_empty());
    if let Some(password) = password { validate_password_line(password)?; }
    let command = if privileged {
        let sudo = if password.is_some() {
            "sudo -S -p '' --"
        } else {
            "sudo -n --"
        };
        format!("export LC_ALL=C; if [ \"$(id -u)\" -eq 0 ]; then sh -c {script}; else {sudo} sh -c {script} sh \"$HOME\" \"${{XDG_CONFIG_HOME:-$HOME/.config}}\"; fi", script = shell_quote(&format!("export HOME=\"${{1:-$HOME}}\"; export XDG_CONFIG_HOME=\"${{2:-${{XDG_CONFIG_HOME:-$HOME/.config}}}}\"; {}", script)))
    } else {
        script
    };
    let command = if password.is_some() {
        build_ssh_pipe_command(host, &command)
    } else {
        build_ssh_command(host, &command)
    };
    run_command(command, password, Some(host))
}

fn remote_systemctl(
    host: &SshRemoteHost,
    user_mode: bool,
    args: &[&str],
    password: Option<&str>,
) -> Result<String, String> {
    let args = args
        .iter()
        .map(|arg| shell_quote(arg))
        .collect::<Vec<_>>()
        .join(" ");
    remote_script(
        host,
        &format!(
            "systemctl --no-ask-password --no-pager {} {}",
            if user_mode { "--user" } else { "" },
            args
        ),
        user_mode,
        !user_mode,
        password,
    )
}

pub fn user_unit_directory() -> Result<PathBuf, String> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(home).join(".config"))
        })
        .ok_or_else(|| "Cannot determine the user's configuration directory".to_string())?;
    Ok(config.join("systemd").join("user"))
}

pub fn validate_unit_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 255
        || name.starts_with('-')
        || name == "."
        || name == ".."
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b":_-.@\\".contains(&byte))
    {
        return Err(
            "Invalid unit name. Use a unit filename, without paths, whitespace or shell syntax."
                .into(),
        );
    }
    Ok(())
}

pub fn service_unit_name(def: &NewServiceDefinition) -> Result<String, String> {
    let name = def.name.trim();
    validate_unit_name(name)?;
    for value in [
        &def.description,
        &def.exec_start,
        &def.working_dir,
        &def.environment,
        &def.restart,
    ] {
        if value.contains(['\n', '\r', '\0']) {
            return Err("Service fields must contain a single line.".into());
        }
    }
    if def.exec_start.trim().is_empty() {
        return Err("ExecStart cannot be empty".into());
    }
    if ![
        "no",
        "always",
        "on-success",
        "on-failure",
        "on-abnormal",
        "on-watchdog",
        "on-abort",
    ]
    .contains(&def.restart.as_str())
    {
        return Err("Unsupported restart policy".into());
    }
    let name = if name.ends_with(".service") { name.to_string() } else { format!("{}.service", name) };
    validate_unit_name(&name)?;
    Ok(name)
}

fn validate_action(unit: &str, action: &str) -> Result<(), String> {
    if ![
        "start",
        "stop",
        "restart",
        "reload",
        "enable",
        "disable",
        "mask",
        "unmask",
        "daemon-reload",
        "finish-create",
    ]
    .contains(&action)
    {
        return Err("Unsupported systemd action".into());
    }
    if action != "daemon-reload" {
        validate_unit_name(unit)?;
    }
    Ok(())
}

fn remote_path(path: &str) -> Result<String, String> {
    if path.contains(['\n', '\r', '\0']) {
        return Err("Invalid unit file path".into());
    }
    if let Some(rest) = path.strip_prefix("~/.config/systemd/user/") {
        Ok(format!(
            "\"${{XDG_CONFIG_HOME:-$HOME/.config}}/systemd/user\"/{}",
            shell_quote(rest)
        ))
    } else if let Some(rest) = path.strip_prefix("~/") {
        Ok(format!("\"$HOME\"/{}", shell_quote(rest)))
    } else if path.starts_with('/') {
        Ok(shell_quote(path))
    } else {
        Err("A unit file path must be absolute or start with ~/".into())
    }
}

fn validate_drop_in(path: &str) -> Result<(), String> {
    let Some((parent, name)) = path.rsplit_once('/') else {
        return Err("Invalid drop-in path".into());
    };
    if path.contains(['\n', '\r', '\0'])
        || !(path.starts_with('/') || path.starts_with("~/"))
        || !parent.ends_with(".d")
        || !name.ends_with(".conf")
        || name.is_empty()
        || path.split('/').any(|part| part == "..")
    {
        return Err("Only .conf files inside a unit's .d directory can be deleted.".into());
    }
    Ok(())
}

fn validate_unit_write_path(path: &str, user_mode: bool) -> Result<(), String> {
    let relative = if user_mode {
        path.strip_prefix("~/.config/systemd/user/")
            .or_else(|| path.split_once("/systemd/user/")
                .filter(|(home, _)| home.starts_with('/') && home.len() > 1)
                .map(|(_, relative)| relative))
    } else {
        path.strip_prefix("/etc/systemd/system/")
    };
    let Some(relative) = relative else {
        return Err("Unit files can only be written inside the Systemd configuration directory.".into());
    };
    if relative.is_empty() || path.contains(['\n', '\r', '\0'])
        || relative.split('/').any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err("Invalid Systemd configuration path.".into());
    }
    Ok(())
}

#[cfg(not(windows))]
fn validate_local_unit_path(path: &str, user_mode: bool) -> Result<(PathBuf, PathBuf), String> {
    let target = PathBuf::from(path);
    let root = if user_mode { user_unit_directory()? } else { PathBuf::from("/etc/systemd/system") };
    let relative = target.strip_prefix(&root).map_err(|_| "Unit files can only be written inside the Systemd configuration directory.".to_string())?;
    if !target.is_absolute() || relative.as_os_str().is_empty()
        || relative.components().any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err("Invalid Systemd configuration path.".into());
    }
    Ok((target, root))
}

#[cfg(not(windows))]
fn validate_local_unit_target(path: &str, user_mode: bool) -> Result<(PathBuf, PathBuf), String> {
    let (target, root) = validate_local_unit_path(path, user_mode)?;
    let root = fs::canonicalize(&root).map_err(|error| format!("Could not resolve Systemd configuration directory: {error}"))?;
    let parent = target.parent().ok_or_else(|| "Invalid unit file path".to_string())?;
    let parent = fs::canonicalize(parent).map_err(|error| format!("Could not resolve unit file directory: {error}"))?;
    if !parent.starts_with(&root) {
        return Err("Unit file destination resolves outside the Systemd configuration directory.".into());
    }
    validate_regular_unit_file(&target)?;
    Ok((target, root))
}

#[cfg(any(not(windows), test))]
fn validate_regular_unit_file(target: &std::path::Path) -> Result<(), String> {
    if let Ok(metadata) = fs::symlink_metadata(target) {
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err("Unit file destination must be a regular, non-symlink file.".into());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn validate_local_unit_parent(parent: &std::path::Path, root: &std::path::Path) -> Result<(), String> {
    let parent = fs::canonicalize(parent).map_err(|error| format!("Could not resolve unit file directory: {error}"))?;
    if parent.starts_with(root) { Ok(()) } else {
        Err("Unit file destination resolves outside the Systemd configuration directory.".into())
    }
}

#[cfg(not(windows))]
fn write_privileged_unit_content(path: &str, content: &str, user_mode: bool, password: Option<&str>) -> Result<(), String> {
    use std::io::Write;
    let (target, root) = validate_local_unit_target(path, user_mode)?;
    let temporary = std::env::temp_dir().join(format!(
        "sl_unit_{}_{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&temporary)
        .map_err(|error| error.to_string())?;
    let result = file
        .write_all(content.as_bytes())
        .map_err(|error| error.to_string())
        .and_then(|_| {
            validate_local_unit_parent(target.parent().ok_or_else(|| "Invalid unit file path".to_string())?, &root)?;
            run_local(
                "sh",
                &["-c", "set -eu; target=$2; dir=${target%/*}; test ! -L \"$target\"; temp=$(mktemp \"$dir/.launcher-unit.XXXXXX\"); trap 'rm -f -- \"$temp\"' EXIT; cat -- \"$1\" > \"$temp\"; if [ -e \"$target\" ]; then chmod --reference=\"$target\" \"$temp\"; else chmod 0644 \"$temp\"; fi; mv -f -- \"$temp\" \"$target\"", "sh", &temporary.to_string_lossy(), path],
                true,
                password,
            )
            .map(|_| ())
        });
    drop(file);
    let _ = fs::remove_file(&temporary);
    result
}
