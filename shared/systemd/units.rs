use super::*;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnitFilesInfo {
    pub fragment_path: Option<String>,
    pub drop_in_paths: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnitDependenciesInfo {
    pub requires: Vec<String>,
    pub wants: Vec<String>,
    pub required_by: Vec<String>,
    pub wanted_by: Vec<String>,
    pub after: Vec<String>,
    pub before: Vec<String>,
    pub conflicts: Vec<String>,
    pub part_of: Vec<String>,
    pub binds_to: Vec<String>,
    pub tree_output: String,
}

pub fn parse_show_files_output(stdout: &str) -> UnitFilesInfo {
    let mut info = UnitFilesInfo::default();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("FragmentPath=") {
            let path = rest.trim();
            if !path.is_empty() {
                info.fragment_path = Some(path.to_string());
            }
        } else if let Some(rest) = trimmed.strip_prefix("DropInPaths=") {
            for p in rest.split_whitespace() {
                if !p.is_empty() && !info.drop_in_paths.contains(&p.to_string()) {
                    info.drop_in_paths.push(p.to_string());
                }
            }
        }
    }
    info
}

pub fn parse_show_dependencies_output(stdout: &str) -> UnitDependenciesInfo {
    let mut info = UnitDependenciesInfo::default();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some((key, val)) = trimmed.split_once('=') {
            let list: Vec<String> = val.split_whitespace().map(|s| s.to_string()).collect();
            match key {
                "Requires" => info.requires = list,
                "Wants" => info.wants = list,
                "RequiredBy" => info.required_by = list,
                "WantedBy" => info.wanted_by = list,
                "After" => info.after = list,
                "Before" => info.before = list,
                "Conflicts" => info.conflicts = list,
                "PartOf" => info.part_of = list,
                "BindsTo" => info.binds_to = list,
                _ => {}
            }
        }
    }
    info
}

#[cfg(not(windows))]
pub fn get_local_unit_files(unit: &str, user_mode: bool) -> Result<UnitFilesInfo, String> {
    validate_unit_name(unit)?;
    let mut args = vec![
        "show",
        "-p",
        "FragmentPath",
        "-p",
        "DropInPaths",
        "--",
        unit,
    ];
    if user_mode {
        args.insert(0, "--user");
    }
    // systemctl knows the actual search paths, including XDG, vendor and runtime units.
    let output = run_local("systemctl", &args, false, None)?;
    Ok(parse_show_files_output(&output))
}

pub fn get_remote_unit_files(
    host: &SshRemoteHost,
    unit: &str,
    user_mode: bool,
) -> Result<UnitFilesInfo, String> {
    validate_unit_name(unit)?;
    let script = format!(
        "systemctl {} show -p FragmentPath -p DropInPaths -- {}",
        if user_mode { "--user" } else { "" },
        shell_quote(unit)
    );
    Ok(parse_show_files_output(&remote_script(
        host, &script, user_mode, false, None,
    )?))
}

#[cfg(not(windows))]
pub fn read_local_unit_file(path: &str, sudo_password: Option<&str>) -> Result<String, String> {
    match fs::read_to_string(path) {
        Ok(content) => Ok(content),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            run_local("cat", &["--", path], true, sudo_password)
        }
        Err(error) => Err(format!("Could not read {}: {}", path, error)),
    }
}

pub fn read_remote_unit_file(
    host: &SshRemoteHost,
    path: &str,
    sudo_password: Option<&str>,
) -> Result<String, String> {
    let script = format!("cat -- {}", remote_path(path)?);
    match remote_script(host, &script, false, false, None) {
        Ok(output) => Ok(output),
        Err(error) if error.to_ascii_lowercase().contains("permission denied") => {
            remote_script(host, &script, false, true, sudo_password)
        }
        Err(error) => Err(error),
    }
}

#[cfg(not(windows))]
pub fn write_local_unit_file(
    path: &str,
    content: &str,
    user_mode: bool,
    sudo_password: Option<&str>,
) -> Result<String, String> {
    let (target, root) = validate_local_unit_target(path, user_mode)?;
    // Permissions, not /home or /.config substrings, determine whether sudo is needed.
    let parent = target.parent().ok_or_else(|| "Invalid unit file path".to_string())?;
    validate_local_unit_parent(parent, &root)?;
    let write = (|| {
        use std::io::Write;
        let mode = fs::metadata(&target).ok().map(|metadata| metadata.permissions());
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(content.as_bytes())?;
        temp.as_file().sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = mode.map(|permissions| permissions.mode() & 0o777).unwrap_or(0o644);
            temp.as_file().set_permissions(fs::Permissions::from_mode(mode))?;
        }
        temp.persist(&target).map(|_| ()).map_err(|error| error.error)
    })();
    match write {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied && !user_mode => {
            write_privileged_unit_content(path, content, user_mode, sudo_password)?
        }
        Err(error) => return Err(format!("Could not write {}: {}", path, error)),
    }
    local_systemctl(user_mode, &["daemon-reload"], sudo_password)
        .map_err(|error| format!("File saved, but daemon reload failed: {}", error))?;
    Ok(format!("Saved {} and reloaded daemon", path))
}

pub fn write_remote_unit_file(
    host: &SshRemoteHost,
    path: &str,
    content: &str,
    user_mode: bool,
    sudo_password: Option<&str>,
) -> Result<String, String> {
    remote_write_content(host, path, content, user_mode, sudo_password, false)
}

#[cfg(not(windows))]
pub fn delete_local_drop_in(
    path: &str,
    user_mode: bool,
    sudo_password: Option<&str>,
) -> Result<String, String> {
    validate_drop_in(path)?;
    let (target, _) = validate_local_unit_target(path, user_mode)?;
    match fs::remove_file(target) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied && !user_mode => {
            run_local("rm", &["-f", "--", path], true, sudo_password)?;
        }
        Err(error) => return Err(format!("Could not delete {}: {}", path, error)),
    }
    local_systemctl(user_mode, &["daemon-reload"], sudo_password)
        .map_err(|error| format!("File deleted, but daemon reload failed: {}", error))?;
    Ok(format!("Deleted {} and reloaded daemon", path))
}

pub fn delete_remote_drop_in(
    host: &SshRemoteHost,
    path: &str,
    user_mode: bool,
    sudo_password: Option<&str>,
) -> Result<String, String> {
    validate_drop_in(path)?;
    validate_unit_write_path(path, user_mode)?;
    let script = format!("rm -f -- {}", remote_path(path)?);
    match remote_script(host, &script, false, false, None) {
        Ok(_) => {}
        Err(error) if !user_mode && error.to_ascii_lowercase().contains("permission denied") => {
            remote_script(host, &script, false, true, sudo_password)?;
        }
        Err(error) => return Err(error),
    }
    remote_systemctl(host, user_mode, &["daemon-reload"], sudo_password)
        .map_err(|error| format!("File deleted, but daemon reload failed: {}", error))?;
    Ok("Drop-in deleted and daemon reloaded".into())
}

#[cfg(not(windows))]
pub fn get_local_unit_dependencies(
    unit: &str,
    user_mode: bool,
) -> Result<UnitDependenciesInfo, String> {
    validate_unit_name(unit)?;
    let mut args = vec![
        "show",
        "-p",
        "Requires",
        "-p",
        "Wants",
        "-p",
        "RequiredBy",
        "-p",
        "WantedBy",
        "-p",
        "After",
        "-p",
        "Before",
        "-p",
        "Conflicts",
        "-p",
        "PartOf",
        "-p",
        "BindsTo",
        "--",
        unit,
    ];
    if user_mode {
        args.insert(0, "--user");
    }
    let mut info = parse_show_dependencies_output(&run_local("systemctl", &args, false, None)?);
    let mut tree_args = vec!["list-dependencies", "--all", "--no-pager", "--", unit];
    if user_mode {
        tree_args.insert(0, "--user");
    }
    info.tree_output = run_local("systemctl", &tree_args, false, None)?;
    Ok(info)
}

pub fn get_remote_unit_dependencies(
    host: &SshRemoteHost,
    unit: &str,
    user_mode: bool,
) -> Result<UnitDependenciesInfo, String> {
    validate_unit_name(unit)?;
    let script = format!("systemctl {flag} show -p Requires -p Wants -p RequiredBy -p WantedBy -p After -p Before -p Conflicts -p PartOf -p BindsTo -- {unit} && printf '\\n---TREE---\\n' && systemctl {flag} list-dependencies --all --no-pager -- {unit}", flag = if user_mode { "--user" } else { "" }, unit = shell_quote(unit));
    let output = remote_script(host, &script, user_mode, false, None)?;
    let (properties, tree) = output
        .split_once("\n---TREE---\n")
        .ok_or_else(|| "Incomplete dependency response".to_string())?;
    let mut info = parse_show_dependencies_output(properties);
    info.tree_output = tree.trim_end().to_string();
    Ok(info)
}

pub(super) fn enabled_state(output: &str) -> Result<bool, String> {
    match output.trim() {
        "enabled" | "enabled-runtime" => Ok(true),
        "disabled" | "static" | "indirect" | "masked" | "masked-runtime" | "generated"
        | "transient" | "linked" | "linked-runtime" | "alias" => Ok(false),
        _ => Err(format!(
            "Cannot determine unit enablement: {}",
            output.trim()
        )),
    }
}

#[cfg(not(windows))]
pub fn is_local_service_enabled(unit: &str, user_mode: bool) -> Result<bool, String> {
    validate_unit_name(unit)?;
    let mut command = Command::new("systemctl");
    command.env("LC_ALL", "C").arg("--no-pager");
    if user_mode {
        command.arg("--user");
    }
    command.args(["is-enabled", "--", unit]);
    let output = read_command(command, None, None)?;
    let state = String::from_utf8_lossy(&output.stdout);
    if let Ok(enabled) = enabled_state(&state) {
        return Ok(enabled);
    }
    checked_output(output, "Query unit enablement").and_then(|output| enabled_state(&output))
}

pub fn is_remote_service_enabled(
    host: &SshRemoteHost,
    unit: &str,
    user_mode: bool,
) -> Result<bool, String> {
    validate_unit_name(unit)?;
    let script = format!("state=$(systemctl {} is-enabled -- {}); status=$?; case \"$state\" in enabled|enabled-runtime|disabled|static|indirect|masked|masked-runtime|generated|transient|linked|linked-runtime|alias) printf '%s' \"$state\";; *) exit \"$status\";; esac", if user_mode { "--user" } else { "" }, shell_quote(unit));
    enabled_state(&remote_script(host, &script, user_mode, false, None)?)
}

pub fn validate_drop_in_name(name: &str) -> Result<(), String> {
    validate_unit_name(name)?;
    if name.starts_with('.') || !name.ends_with(".conf") {
        return Err("Use a drop-in filename ending in .conf, without directories.".into());
    }
    Ok(())
}

#[cfg(not(windows))]
pub(super) fn create_unit_file(path: &str, content: &str, user_mode: bool, password: Option<&str>) -> Result<(), String> {
    use std::io::Write;
    validate_local_unit_path(path, user_mode)?;
    let target = PathBuf::from(path);
    if !target.is_absolute() {
        return Err("A unit file path must be absolute".into());
    }
    let parent = target
        .parent()
        .ok_or_else(|| "Invalid unit file path".to_string())?;
    let create = fs::create_dir_all(parent).and_then(|_| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o644);
        }
        let mut file = options.open(&target)?;
        let result = file.write_all(content.as_bytes());
        if result.is_err() {
            drop(file);
            let _ = fs::remove_file(&target);
        }
        result
    });
    match create {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied && !user_mode => {
            use base64::Engine;
            let encoded = base64::engine::general_purpose::STANDARD.encode(content);
            let script = format!(
                "set -eu; dir={}; mkdir -p -- \"$dir\"; temp=$(mktemp \"$dir/.launcher-unit.XXXXXX\"); trap 'rm -f -- \"$temp\"' EXIT; printf '%s' {} | base64 -d > \"$temp\"; chmod 0644 \"$temp\"; ln -- \"$temp\" {}",
                shell_quote(&parent.to_string_lossy()),
                shell_quote(&encoded),
                shell_quote(path)
            );
            run_local("sh", &["-c", &script], true, password).map(|_| ())
        }
        Err(error) => Err(format!("Could not create {}: {}", path, error)),
    }
}

#[cfg(not(windows))]
pub fn create_local_drop_in(
    path: &str,
    content: &str,
    user_mode: bool,
    password: Option<&str>,
) -> Result<String, String> {
    validate_drop_in(path)?;
    validate_local_unit_path(path, user_mode)?;
    create_unit_file(path, content, user_mode, password)?;
    local_systemctl(user_mode, &["daemon-reload"], password)
        .map_err(|error| format!("Drop-in created, but daemon reload failed: {}", error))?;
    Ok(format!("Created {} and reloaded daemon", path))
}

pub(super) fn remote_write_content(
    host: &SshRemoteHost,
    path: &str,
    content: &str,
    user_mode: bool,
    password: Option<&str>,
    create_new: bool,
) -> Result<String, String> {
    use base64::Engine;
    validate_unit_write_path(path, user_mode)?;
    let path = remote_path(path)?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(content);
    let script = format!(
        "set -eu; target={path}; dir=$(dirname -- \"$target\"); mkdir -p -- \"$dir\"; test ! -L \"$target\"; temp=$(mktemp \"$dir/.launcher-unit.XXXXXX\"); trap 'rm -f -- \"$temp\"' EXIT; printf '%s' {content} | base64 -d > \"$temp\"; if [ -e \"$target\" ]; then chmod --reference=\"$target\" \"$temp\"; else chmod 0644 \"$temp\"; fi; {install}",
        install = if create_new { "ln -- \"$temp\" \"$target\"" } else { "mv -f -- \"$temp\" \"$target\"" },
        content = shell_quote(&encoded)
    );
    match remote_script(host, &script, false, false, None) {
        Ok(_) => {}
        Err(error) if !user_mode && error.to_ascii_lowercase().contains("permission denied") => {
            remote_script(host, &script, false, true, password)?;
        }
        Err(error) => return Err(error),
    }
    remote_systemctl(host, user_mode, &["daemon-reload"], password)
        .map_err(|error| format!("File saved, but daemon reload failed: {}", error))?;
    Ok("Unit file saved and daemon reloaded".into())
}

pub fn create_remote_drop_in(
    host: &SshRemoteHost,
    path: &str,
    content: &str,
    user_mode: bool,
    password: Option<&str>,
) -> Result<String, String> {
    validate_drop_in(path)?;
    remote_write_content(host, path, content, user_mode, password, true)
}

pub(super) fn parse_unit_status(unit: &str, user_mode: bool, output: &str) -> SystemdService {
    let values: std::collections::HashMap<_, _> = output
        .lines()
        .filter_map(|line| line.split_once('='))
        .collect();
    SystemdService {
        name: unit.to_string(),
        is_user: user_mode,
        load_state: values.get("LoadState").unwrap_or(&"unknown").to_string(),
        active_state: values.get("ActiveState").unwrap_or(&"unknown").to_string(),
        sub_state: values.get("SubState").unwrap_or(&"unknown").to_string(),
        description: values.get("Description").unwrap_or(&"").to_string(),
    }
}

#[cfg(not(windows))]
pub fn get_local_unit_status(unit: &str, user_mode: bool) -> Result<SystemdService, String> {
    validate_unit_name(unit)?;
    let mut args = vec![
        "show",
        "-p",
        "LoadState",
        "-p",
        "ActiveState",
        "-p",
        "SubState",
        "-p",
        "Description",
        "--",
        unit,
    ];
    if user_mode {
        args.insert(0, "--user");
    }
    Ok(parse_unit_status(
        unit,
        user_mode,
        &run_local("systemctl", &args, false, None)?,
    ))
}

pub fn get_remote_unit_status(
    host: &SshRemoteHost,
    unit: &str,
    user_mode: bool,
) -> Result<SystemdService, String> {
    validate_unit_name(unit)?;
    let script = format!(
        "systemctl {} show -p LoadState -p ActiveState -p SubState -p Description -- {}",
        if user_mode { "--user" } else { "" },
        shell_quote(unit)
    );
    Ok(parse_unit_status(
        unit,
        user_mode,
        &remote_script(host, &script, user_mode, false, None)?,
    ))
}
