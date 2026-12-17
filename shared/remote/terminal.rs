use super::{shell_quote, ssh_policy_args, Command, SshRemoteHost};

/// Launch an external terminal running an interactive SSH session to this host
pub fn launch_external_ssh_terminal(host: &SshRemoteHost) -> Result<(), String> {
    launch_ssh_in_terminal(host, None)
}

/// Launch an external terminal running a specific command on this remote host.
pub fn launch_external_ssh_command(host: &SshRemoteHost, cmd_to_run: &str) -> Result<(), String> {
    launch_ssh_in_terminal(host, Some(cmd_to_run))
}

fn launch_ssh_in_terminal(host: &SshRemoteHost, command: Option<&str>) -> Result<(), String> {
    let mut args = vec![
        "-t".to_owned(), "-p".to_owned(), host.port.to_string(),
    ];
    args.extend(ssh_policy_args(host).into_iter().map(str::to_owned));
    if !host.key_path.trim().is_empty() {
        args.extend(["-i".to_owned(), host.key_path.trim().to_owned()]);
    }
    args.extend(["--".to_owned(), format!("{}@{}", host.user.trim(), host.host.trim())]);
    match (host.remote_cwd.trim(), command) {
        ("", None) => {}
        ("", Some(command)) => args.push(command.to_owned()),
        (cwd, None) => args.push(format!("cd {} && exec bash -l", shell_quote(cwd))),
        (cwd, Some(command)) => args.push(format!("cd {} && {}", shell_quote(cwd), command)),
    }

    // The external terminal prompts for credentials when key or agent authentication fails.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        Command::new("ssh.exe").args(args).creation_flags(0x00000010)
            .spawn().map_err(|e| format!("Failed to open SSH terminal: {e}"))?;
    }

    #[cfg(not(windows))]
    {
        use std::io::Write;
        use std::os::unix::{fs::PermissionsExt, process::CommandExt};
        let mut script = tempfile::NamedTempFile::new()
            .map_err(|e| format!("Could not create SSH launcher: {e}"))?;
        let args = args.iter().map(|arg| shell_quote(arg)).collect::<Vec<_>>().join(" ");
        writeln!(script, "#!/bin/sh\nrm -f -- \"$0\"\nssh {args}\nprintf '\\nPress Enter to close… '\nread -r ignored")
            .map_err(|e| format!("Could not write SSH launcher: {e}"))?;
        script.as_file().set_permissions(std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("Could not make SSH launcher executable: {e}"))?;
        let (terminal, terminal_args) = crate::service::find_terminal()
            .unwrap_or(("x-terminal-emulator", &["-e"]));
        // Close the writable handle before executing the script.
        let path = script.into_temp_path().keep()
            .map_err(|e| format!("Could not retain SSH launcher: {e}"))?;
        if let Err(error) = Command::new(terminal).args(terminal_args).arg(&path).process_group(0).spawn() {
            let _ = std::fs::remove_file(&path);
            return Err(format!("Failed to open SSH terminal: {error}"));
        }
    }
    Ok(())
}

/// Parse ~/.ssh/config to import existing configured hosts
pub fn import_from_ssh_config() -> Vec<SshRemoteHost> {
    let home = match std::env::var("HOME") {
        Ok(h) => std::path::PathBuf::from(h),
        Err(_) => return Vec::new(),
    };
    let config_path = home.join(".ssh/config");
    let content = match std::fs::read_to_string(&config_path) {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };

    parse_ssh_config_str(&content, &home)
}

pub fn parse_ssh_config_str(content: &str, home: &std::path::Path) -> Vec<SshRemoteHost> {
    let mut hosts = Vec::new();
    let mut current_name: Option<String> = None;
    let mut current_host = String::new();
    let mut current_user = "ubuntu".to_string();
    let mut current_port: u16 = 22;
    let mut current_key = String::new();

    let flush = |hosts: &mut Vec<SshRemoteHost>, name: &mut Option<String>, host: &mut String, user: &mut String, port: &mut u16, key: &mut String| {
        if let Some(n) = name.take() {
            if n != "*" && !n.contains('?') {
                let actual_host = if host.is_empty() { n.clone() } else { host.clone() };
                let id = format!("ssh_{}", n.to_lowercase().replace([' ', '.', '-'], "_"));
                hosts.push(SshRemoteHost {
                    id,
                    name: n,
                    host: actual_host,
                    port: *port,
                    user: user.clone(),
                    key_path: key.clone(),
                    password: String::new(),
                    credential_ref: None,
                    remote_cwd: String::new(),
                    use_agent: true,
                    strict_host_key: false,
                    rdp: None,
                    vnc: None,
                });
            }
        }
        *host = String::new();
        *user = "ubuntu".to_string();
        *port = 22;
        *key = String::new();
    };

    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let mut parts = line.split_whitespace();
        let key = parts.next().unwrap_or("").to_lowercase();
        let val = parts.next().unwrap_or("").to_string();

        if key == "host" {
            flush(&mut hosts, &mut current_name, &mut current_host, &mut current_user, &mut current_port, &mut current_key);
            current_name = Some(val);
        } else if key == "hostname" {
            current_host = val;
        } else if key == "user" {
            current_user = val;
        } else if key == "port" {
            if let Ok(p) = val.parse::<u16>() {
                current_port = p;
            }
        } else if key == "identityfile" {
            let expanded = if val.starts_with("~/") {
                format!("{}/{}", home.display(), &val[2..])
            } else {
                val
            };
            current_key = expanded;
        }
    }

    flush(&mut hosts, &mut current_name, &mut current_host, &mut current_user, &mut current_port, &mut current_key);
    hosts
}
