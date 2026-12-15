use super::*;

#[cfg(not(target_os = "windows"))]
pub fn find_terminal() -> Option<(&'static str, &'static [&'static str])> {
    let terminals: &[(&str, &[&str])] = &[
        ("ptyxis", &["--new-window", "--"]),
        ("kgx", &["-e"]),
        ("gnome-terminal", &["--"]),
        ("konsole", &["-e"]),
        ("xfce4-terminal", &["-e"]),
        ("x-terminal-emulator", &["-e"]),
        ("alacritty", &["-e"]),
        ("kitty", &[]),
        ("wezterm", &["start", "--"]),
        ("tilix", &["-e"]),
        ("xterm", &["-e"]),
        ("foot", &[]),
        ("mate-terminal", &["-e"]),
        ("lxterminal", &["-e"]),
        ("terminator", &["-x"]),
        ("xdg-terminal-exec", &[]),
    ];

    let path_var = std::env::var("PATH").unwrap_or_default();
    let dirs: Vec<std::path::PathBuf> = std::env::split_paths(&path_var).collect();

    for (term, args) in terminals {
        for dir in &dirs {
            let candidate = dir.join(term);
            if candidate.is_file() {
                return Some((*term, *args));
            }
        }
    }
    None
}

pub fn open_folder(cwd: &str) {
    let path = if cwd.trim().is_empty() || cwd.trim() == "." {
        std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."))
    } else {
        let p = std::path::Path::new(cwd.trim());
        if p.is_relative() {
            std::env::current_dir().map(|cd| cd.join(p)).unwrap_or_else(|_| p.to_path_buf())
        } else {
            p.to_path_buf()
        }
    };

    launcher_core::runtime_work::spawn(move || {
        #[cfg(target_os = "linux")]
        {
            let _ = Command::new("xdg-open").arg(&path).spawn();
        }
        #[cfg(target_os = "macos")]
        {
            let _ = Command::new("open").arg(&path).spawn();
        }
        #[cfg(target_os = "windows")]
        {
            let _ = Command::new("explorer.exe").arg(&path).spawn();
        }
    });
}

pub fn open_in_vscode(cwd: &str) {
    let path = if cwd.trim().is_empty() || cwd.trim() == "." {
        std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."))
    } else {
        let p = std::path::Path::new(cwd.trim());
        if p.is_relative() {
            std::env::current_dir().map(|cd| cd.join(p)).unwrap_or_else(|_| p.to_path_buf())
        } else {
            p.to_path_buf()
        }
    };

    launcher_core::runtime_work::spawn(move || {
        #[cfg(target_os = "windows")]
        {
            if Command::new("code.cmd").arg(&path).spawn().is_err() {
                let _ = Command::new("code").arg(&path).spawn();
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            if Command::new("code").arg(&path).spawn().is_err() {
                if Command::new("codium").arg(&path).spawn().is_err() {
                    let _ = Command::new("code-insiders").arg(&path).spawn();
                }
            }
        }
    });
}

pub fn open_in_console(name: &str, pid: Option<u32>, port: u16, cwd: &str, cmd_str: &str) {
    let name = name.to_string();
    let cwd = cwd.to_string();
    let cmd_str = cmd_str.to_string();
    launcher_core::runtime_work::spawn(move || {
        let _ = launch_external_terminal(&name, pid, port, &cwd, &cmd_str);
    });
}

pub fn launch_external_terminal(
    name: &str,
    pid: Option<u32>,
    port: u16,
    cwd: &str,
    cmd_str: &str,
) -> Result<(), String> {
    let cwd_path = if cwd.is_empty() { "." } else { cwd };
    #[cfg(not(target_os = "windows"))]
    {
        let pid_num = pid.unwrap_or(0);
        let cwd_path = std::path::absolute(cwd_path)
            .map_err(|error| format!("Failed to resolve terminal directory: {error}"))?;
        use std::io::Write;
        let mut script = tempfile::Builder::new().prefix("launcher-term-").suffix(".sh").tempfile()
            .map_err(|error| format!("Failed to create terminal script: {error}"))?;
        script.write_all(external_terminal_script(name, pid_num, port, &cwd_path.to_string_lossy(), cmd_str).as_bytes())
            .map_err(|error| format!("Failed to write terminal script: {error}"))?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            script.as_file().set_permissions(std::fs::Permissions::from_mode(0o700))
                .map_err(|error| format!("Failed to set terminal script permissions: {error}"))?;
        }

        let script_path = script.into_temp_path();
        let script_str = script_path.to_string_lossy().to_string();

        #[cfg(target_os = "macos")]
        {
            let mut cmd = Command::new("open");
            cmd.args(&["-a", "Terminal", &script_str]);
            cmd.spawn().map_err(|e| format!("Failed to spawn Terminal: {}", e))?;
        }

        #[cfg(not(target_os = "macos"))]
        {
            let chosen = find_terminal();

            let mut cmd;
            if let Some((term, args)) = chosen {
                cmd = Command::new(term);
                for arg in args {
                    cmd.arg(arg);
                }
                cmd.arg(&script_str);
            } else {
                let mut fallback_spawned = false;
                for fb in &["x-terminal-emulator", "xterm", "sh"] {
                    let mut c = Command::new(fb);
                    if *fb == "sh" {
                        c.arg(&script_str);
                    } else {
                        c.args(&["-e", &script_str]);
                    }
                    if c.spawn().is_ok() {
                        fallback_spawned = true;
                        break;
                    }
                }
                if !fallback_spawned {
                    return Err("No compatible terminal emulator found on this system".to_string());
                }
                script_path.keep().map_err(|error| error.to_string())?;
                return Ok(());
            }

            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                cmd.process_group(0);
            }
            cmd.spawn().map_err(|e| format!("Failed to spawn terminal: {}", e))?;
        }
        script_path.keep().map_err(|error| error.to_string())?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let _ = (name, pid, port, cmd_str);
        crate::service_platform::open_system_terminal(std::path::Path::new(cwd_path))
    }
}

#[cfg(not(target_os = "windows"))]
pub(super) fn external_terminal_script(name: &str, pid: u32, port: u16, cwd: &str, command: &str) -> String {
    let quote = crate::remote::shell_quote;
    format!(r#"#!/usr/bin/env bash
rm -f -- "$0"
if ! cd -- {cwd_operand}; then
    printf '%s\n' 'Could not open the requested directory.'
fi
printf '%s\n' '==========================================================' ' Server Launcher: External Terminal' {name} ' Port    : :{port}' ' PID     : {pid}' {cwd} {command} '==========================================================' ''
if command -v journalctl >/dev/null 2>&1 && [ {pid} -gt 0 ]; then
    printf '%s\n' '--- Systemd / journald output for PID {pid} ---'
    journalctl -b _PID={pid} -n 25 --no-pager 2>/dev/null || true
fi
printf '%s\n' 'Type exit or press Ctrl+D to close.'
exec bash
"#,
        cwd_operand = quote(cwd),
        name = quote(&format!(" Service : {name}")),
        cwd = quote(&format!(" CWD     : {cwd}")),
        command = quote(&format!(" Command : {command}")),
    )
}

pub(super) fn spawn_own_console(
    key: &str,
    name: &str,
    cmd_str: &str,
    cwd_str: &str,
    env_vars: &std::collections::HashMap<String, String>,
) -> std::io::Result<(Child, Run)> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let _ = key;
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/D", "/K", cmd_str]);
        cmd.creation_flags(0x00000010); // CREATE_NEW_CONSOLE keeps this child tracked.
        if !cwd_str.is_empty() && cwd_str != "." {
            cmd.current_dir(cwd_str);
        }
        cmd.envs(env_vars);
        let run = Run::new(&cmd, Source::ServerProcess, Some(name));
        let child = spawn_logged(&mut cmd, &run)?;
        Ok((child, run))
    }

    #[cfg(not(target_os = "windows"))]
    {
        use std::io::Write;
        validate_server_key(key)?;

        let pid_path = std::env::temp_dir().join(format!("launcher_{key}.pid"));
        let quote = crate::remote::shell_quote;
        let mut script = tempfile::Builder::new().prefix("launcher-server-").suffix(".sh").tempfile()?;
        write!(script, r#"#!/usr/bin/env bash
rm -f -- "$0"
pid_file={pid_path}
if (umask 077; set -o noclobber; printf '%s\n' "$$" > "$pid_file") 2>/dev/null; then
    trap 'rm -f -- "$pid_file"' EXIT
fi
printf '\033]0;%s\007' {title}
bash -c {command}
status=$?
printf '\n[launcher] Process exited with code %s.\n' "$status"
read -n 1 -s -r -p 'Press any key to close this terminal...'
exit "$status"
"#,
            pid_path = quote(&pid_path.to_string_lossy()),
            title = quote(&format!("Server - {}", name.replace(char::is_control, ""))),
            command = quote(cmd_str),
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            script.as_file().set_permissions(std::fs::Permissions::from_mode(0o700))?;
        }

        let script_path = script.into_temp_path();
        let script_str = script_path.to_string_lossy().to_string();
        let chosen = find_terminal();

        let mut cmd;
        if let Some((term, args)) = chosen {
            cmd = Command::new(term);
            for arg in args {
                cmd.arg(arg);
            }
            cmd.arg(&script_str);
        } else {
            cmd = Command::new("bash");
            cmd.arg(&script_str);
        }

        if !cwd_str.is_empty() && cwd_str != "." {
            cmd.current_dir(cwd_str);
        }
        cmd.envs(env_vars);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let mut server_command = Command::new("bash");
        server_command.arg("-c").arg(cmd_str);
        if !cwd_str.is_empty() && cwd_str != "." {
            server_command.current_dir(cwd_str);
        }
        let run = Run::new(&server_command, Source::ServerProcess, Some(name));
        let child = spawn_logged(&mut cmd, &run)?;
        script_path.keep().map_err(|error| error.error)?;
        Ok((child, run))
    }
}
