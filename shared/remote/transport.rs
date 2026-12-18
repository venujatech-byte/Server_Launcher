use super::{configure_saved_ssh_askpass, ssh_policy_args, Command, SshRemoteHost};

pub fn is_sshpass_available() -> bool {
    #[cfg(unix)]
    {
        Command::new("sshpass")
            .arg("-V")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

pub(crate) fn ssh_transport(host: &SshRemoteHost, connect_timeout_seconds: u64) -> Command {
    ssh_transport_with_keepalives(host, connect_timeout_seconds, 2)
}

pub(crate) fn ssh_transport_with_keepalives(
    host: &SshRemoteHost, connect_timeout_seconds: u64, missed_replies: u8,
) -> Command {
    let has_password = !host.password.trim().is_empty();
    let mut cmd;

    #[cfg(target_os = "linux")]
    let protected = crate::ssh_credentials::protected_ssh_command(host, "ssh");
    #[cfg(not(target_os = "linux"))]
    let protected: Option<Command> = None;
    if let Some(command) = protected {
        cmd = command;
    } else if has_password && is_sshpass_available() {
        cmd = Command::new("sshpass");
        cmd.arg("-e").arg("ssh");
        cmd.env("SSHPASS", host.password.trim());
    } else {
        cmd = Command::new("ssh");
        if !configure_saved_ssh_askpass(&mut cmd, host) && !has_password {
            cmd.arg("-o").arg("BatchMode=yes");
        }
    }

    configure_transport(&mut cmd, host, connect_timeout_seconds, missed_replies);
    cmd
}

fn configure_transport(cmd: &mut Command, host: &SshRemoteHost, connect_timeout_seconds: u64, missed_replies: u8) {
    cmd.args(ssh_policy_args(host)).arg("-o").arg(format!("ConnectTimeout={connect_timeout_seconds}"))
        .arg("-o").arg("ServerAliveInterval=15")
        .arg("-o").arg(format!("ServerAliveCountMax={missed_replies}"))
        .arg("-p").arg(host.port.to_string());

    if !host.key_path.trim().is_empty() {
        cmd.arg("-i").arg(host.key_path.trim());
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn build_ssh_command_with_password(
    host: &SshRemoteHost,
    remote_cmd: &str,
    password: &str,
) -> std::io::Result<Command> {
    let mut command = crate::ssh_credentials::reviewed_ssh_password_command("ssh", password)?;
    configure_transport(&mut command, host, 5, 2);
    Ok(finish_command(host, remote_cmd, command))
}

pub fn build_ssh_command(host: &SshRemoteHost, remote_cmd: &str) -> Command {
    build_ssh_command_with_connect_timeout(host, remote_cmd, 5)
}

pub(crate) fn build_ssh_command_with_connect_timeout(
    host: &SshRemoteHost,
    remote_cmd: &str,
    connect_timeout_seconds: u64,
) -> Command {
    finish_command(host, remote_cmd, ssh_transport(host, connect_timeout_seconds))
}

pub(crate) fn build_ssh_pipe_command(host: &SshRemoteHost, remote_cmd: &str) -> Command {
    let mut verified = host.clone();
    verified.strict_host_key = true;
    let mut cmd = ssh_transport(&verified, 5);
    // Recheck the host on this connection; an existing master uses its own policy.
    cmd.args(["-T", "-o", "ControlMaster=no", "-S", "none"]);
    finish_command(host, remote_cmd, cmd)
}

fn finish_command(host: &SshRemoteHost, remote_cmd: &str, mut cmd: Command) -> Command {
    cmd.arg("--").arg(format!("{}@{}", host.user.trim(), host.host.trim()));
    let cwd = host.remote_cwd.trim();
    if cwd.is_empty() {
        cmd.arg(remote_cmd);
    } else {
        cmd.arg(format!("cd {} 2>/dev/null || true; {}", super::shell_quote(cwd), remote_cmd));
    }
    #[cfg(windows)]
    crate::commands::hide_console(&mut cmd);
    cmd
}

#[cfg(test)]
#[test]
fn only_credential_input_requires_an_independent_connection() {
    let host: SshRemoteHost = serde_json::from_str(
        r#"{"id":"test","name":"test","host":"example.invalid","user":"fixture","remote_cwd":"one two"}"#,
    ).unwrap();
    let ordinary = build_ssh_command(&host, "true");
    let protected = build_ssh_pipe_command(&host, "true");
    let plain: Vec<_> = ordinary.get_args().collect();
    let pipe: Vec<_> = protected.get_args().collect();
    assert!(plain.iter().any(|a| *a == "StrictHostKeyChecking=accept-new"));
    assert!(pipe.iter().any(|a| *a == "StrictHostKeyChecking=yes"));
    for flag in ["-T", "ControlMaster=no", "-S", "none"] {
        assert!(pipe.iter().any(|a| *a == flag));
        assert!(!plain.iter().any(|a| *a == flag));
    }
    assert_eq!(&plain[plain.len() - 3..], &pipe[pipe.len() - 3..]);
}
