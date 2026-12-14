use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemdService {
    pub name: String,
    pub load_state: String,
    pub active_state: String,
    pub sub_state: String,
    pub description: String,
    pub is_user: bool,
}

impl SystemdService {
    pub fn is_active(&self) -> bool {
        self.active_state == "active"
    }

    pub fn is_failed(&self) -> bool {
        self.active_state == "failed"
    }
}

pub fn parse_systemctl_output(output: &str, is_user: bool) -> Vec<SystemdService> {
    let mut services = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let clean = trimmed
            .trim_start_matches("●")
            .trim_start_matches('*')
            .trim();
        let parts: Vec<&str> = clean.split_whitespace().collect();
        if parts.len() >= 4 {
            let unit_name = parts[0];
            if !unit_name.ends_with(".service") {
                continue;
            }
            let load_state = parts[1].to_string();
            let active_state = parts[2].to_string();
            let sub_state = parts[3].to_string();
            let description = if parts.len() > 4 {
                parts[4..].join(" ")
            } else {
                String::new()
            };

            services.push(SystemdService {
                name: unit_name.to_string(),
                load_state,
                active_state,
                sub_state,
                description,
                is_user,
            });
        }
    }
    services
}

#[cfg(not(windows))]
pub fn list_local_services(user_mode: bool) -> Result<Vec<SystemdService>, String> {
    let mut cmd = Command::new("systemctl");
    if user_mode {
        cmd.arg("--user");
    }
    cmd.args([
        "list-units",
        "--type=service",
        "--all",
        "--no-pager",
        "--plain",
        "--no-legend",
    ]);

    let stdout = run_command(cmd, None, None)?;
    Ok(parse_systemctl_output(&stdout, user_mode))
}

pub fn list_remote_services(
    host: &SshRemoteHost,
    user_mode: bool,
) -> Result<Vec<SystemdService>, String> {
    // Listing does not require root; do not use an SSH password as a sudo password.
    let output = remote_script(
        host,
        &format!(
            "systemctl {} list-units --type=service --all --no-pager --plain --no-legend",
            if user_mode { "--user" } else { "" }
        ),
        user_mode,
        false,
        None,
    )?;
    Ok(parse_systemctl_output(&output, user_mode))
}

#[cfg(not(windows))]
pub fn control_local_service(
    unit: &str,
    action: &str,
    user_mode: bool,
    sudo_password: Option<&str>,
) -> Result<String, String> {
    validate_action(unit, action)?;
    if action == "finish-create" {
        local_systemctl(user_mode, &["daemon-reload"], sudo_password)?;
        local_systemctl(user_mode, &["enable", "--now", "--", unit], sudo_password)?;
        return Ok(format!("Enabled and started {}", unit));
    }
    let args = if action == "daemon-reload" {
        vec![action]
    } else {
        vec![action, "--", unit]
    };
    local_systemctl(user_mode, &args, sudo_password)?;
    Ok(format!("{} succeeded for {}", action, unit))
}

pub fn control_remote_service(
    host: &SshRemoteHost,
    unit: &str,
    action: &str,
    user_mode: bool,
    sudo_password: Option<&str>,
) -> Result<String, String> {
    validate_action(unit, action)?;
    if action == "finish-create" {
        remote_systemctl(host, user_mode, &["daemon-reload"], sudo_password)?;
        remote_systemctl(
            host,
            user_mode,
            &["enable", "--now", "--", unit],
            sudo_password,
        )?;
        return Ok(format!("Enabled and started {}", unit));
    }
    let args = if action == "daemon-reload" {
        vec![action]
    } else {
        vec![action, "--", unit]
    };
    remote_systemctl(host, user_mode, &args, sudo_password)?;
    Ok(format!("{} succeeded for {}", action, unit))
}

#[cfg(not(windows))]
pub fn fetch_local_journal(
    unit: &str,
    user_mode: bool,
    lines: usize,
    sudo_password: Option<&str>,
) -> Result<String, String> {
    validate_unit_name(unit)?;
    let count = lines.clamp(1, 1000).to_string();
    let mut args = vec!["--no-pager", "-n", count.as_str(), "-u", unit];
    if user_mode {
        args.push("--user");
    }
    match run_local("journalctl", &args, false, None) {
        Ok(output) => Ok(output),
        Err(error)
            if !user_mode
                && (error.to_ascii_lowercase().contains("permission")
                    || needs_sudo_password(&error)) =>
        {
            run_local("journalctl", &args, true, sudo_password)
        }
        Err(error) => Err(error),
    }
}

pub fn fetch_remote_journal(
    host: &SshRemoteHost,
    unit: &str,
    user_mode: bool,
    lines: usize,
    sudo_password: Option<&str>,
) -> Result<String, String> {
    validate_unit_name(unit)?;
    let script = format!(
        "journalctl {} --no-pager -n {} -u {}",
        if user_mode { "--user" } else { "" },
        lines.clamp(1, 1000),
        shell_quote(unit)
    );
    match remote_script(host, &script, user_mode, false, None) {
        Ok(output) => Ok(output),
        Err(error)
            if !user_mode
                && (error.to_ascii_lowercase().contains("permission")
                    || needs_sudo_password(&error)) =>
        {
            remote_script(host, &script, false, true, sudo_password)
        }
        Err(error) => Err(error),
    }
}

#[derive(Debug, Clone)]
pub struct NewServiceDefinition {
    pub name: String,
    pub description: String,
    pub exec_start: String,
    pub working_dir: String,
    pub restart: String,
    pub is_user: bool,
    pub environment: String,
}

impl Default for NewServiceDefinition {
    fn default() -> Self {
        Self {
            name: "custom-app.service".to_string(),
            description: "Custom App Service".to_string(),
            exec_start: "/usr/bin/python3 main.py".to_string(),
            working_dir: String::new(),
            restart: "always".to_string(),
            is_user: true,
            environment: String::new(),
        }
    }
}

impl NewServiceDefinition {
    pub fn generate_service_content(&self) -> String {
        let mut content = String::new();
        content.push_str("[Unit]\n");
        content.push_str(&format!("Description={}\n", self.description.trim()));
        content.push_str("After=network.target\n\n");

        content.push_str("[Service]\n");
        content.push_str("Type=simple\n");
        if !self.working_dir.trim().is_empty() {
            content.push_str(&format!("WorkingDirectory={}\n", self.working_dir.trim()));
        }
        if !self.environment.trim().is_empty() {
            content.push_str(&format!("Environment={}\n", self.environment.trim()));
        }
        content.push_str(&format!("ExecStart={}\n", self.exec_start.trim()));
        content.push_str(&format!("Restart={}\n", self.restart.trim()));
        content.push_str("RestartSec=3\n\n");

        content.push_str("[Install]\n");
        if self.is_user {
            content.push_str("WantedBy=default.target\n");
        } else {
            content.push_str("WantedBy=multi-user.target\n");
        }

        content
    }
}

#[cfg(not(windows))]
pub fn create_local_service(
    def: &NewServiceDefinition,
    sudo_password: Option<&str>,
) -> Result<String, String> {
    let name = service_unit_name(def)?;
    let directory = if def.is_user {
        user_unit_directory()?
    } else {
        PathBuf::from("/etc/systemd/system")
    };
    let target = directory.join(&name);
    units::create_unit_file(
        &target.to_string_lossy(),
        &def.generate_service_content(),
        def.is_user,
        sudo_password,
    )?;
    local_systemctl(def.is_user, &["daemon-reload"], sudo_password)
        .map_err(|error| format!("Unit file created, but daemon reload failed: {}", error))?;
    local_systemctl(
        def.is_user,
        &["enable", "--now", "--", &name],
        sudo_password,
    )
    .map_err(|error| format!("Unit file saved, but enabling/starting failed: {}", error))?;
    Ok(format!("Created, enabled and started {}", name))
}

pub fn create_remote_service(
    host: &SshRemoteHost,
    def: &NewServiceDefinition,
    sudo_password: Option<&str>,
) -> Result<String, String> {
    let name = service_unit_name(def)?;
    let target = if def.is_user {
        format!("~/.config/systemd/user/{}", name)
    } else {
        format!("/etc/systemd/system/{}", name)
    };
    units::remote_write_content(
        host,
        &target,
        &def.generate_service_content(),
        def.is_user,
        sudo_password,
        true,
    )?;
    remote_systemctl(
        host,
        def.is_user,
        &["enable", "--now", "--", &name],
        sudo_password,
    )
    .map_err(|error| format!("Unit file saved, but enabling/starting failed: {}", error))?;
    Ok(format!("Created, enabled and started {}", name))
}
