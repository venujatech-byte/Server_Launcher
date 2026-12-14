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

    if has_password && is_sshpass_available() {
        cmd = Command::new("sshpass");
        cmd.arg("-e").arg("ssh");
        cmd.env("SSHPASS", host.password.trim());
    } else {
        cmd = Command::new("ssh");
        if !configure_saved_ssh_askpass(&mut cmd, host) && !has_password {
            cmd.arg("-o").arg("BatchMode=yes");
        }
    }

    cmd.args(ssh_policy_args(host)).arg("-o").arg(format!("ConnectTimeout={connect_timeout_seconds}"))
        .arg("-o").arg("ServerAliveInterval=15")
        .arg("-o").arg(format!("ServerAliveCountMax={missed_replies}"))
        .arg("-p").arg(host.port.to_string());

    if !host.key_path.trim().is_empty() {
        cmd.arg("-i").arg(host.key_path.trim());
    }

    cmd
}
