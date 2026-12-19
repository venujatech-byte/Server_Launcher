use super::{build_ssh_command, build_ssh_pipe_command, validate_password_line, Run, Source, SshRemoteHost};

/// Reboot the remote SSH host device using sudo authorization.
pub fn reboot_remote_device(host: &SshRemoteHost, sudo_password: &str) -> Result<String, String> {
    run_remote_power_action(host, sudo_password, "reboot")
}

/// Shut down the remote SSH host device using sudo authorization.
pub fn shutdown_remote_device(host: &SshRemoteHost, sudo_password: &str) -> Result<String, String> {
    run_remote_power_action(host, sudo_password, "poweroff")
}

fn run_remote_power_action(host: &SshRemoteHost, password: &str, action: &str) -> Result<String, String> {
    use std::io::Write;
    use std::process::Stdio;
    debug_assert!(matches!(action, "reboot" | "poweroff"));
    #[cfg(target_os = "linux")]
    let protected = if password.is_empty() {
        crate::ssh_credentials::protected_password(host).transpose()?
    } else { None };
    #[cfg(not(target_os = "linux"))]
    let protected: Option<zeroize::Zeroizing<String>> = None;
    let password = if password.is_empty() {
        protected.as_ref().map_or_else(|| host.password.as_str(), |secret| secret.as_str())
    } else { password };
    validate_password_line(password)?;
    let mut command = if password.is_empty() {
        build_ssh_command(host, &format!("sudo -n -- {action}"))
    } else {
        build_ssh_pipe_command(host, &format!("sudo -S -p '' -- {action}"))
    };
    command.stdin(if password.is_empty() { Stdio::null() } else { Stdio::piped() })
        .stdout(Stdio::piped()).stderr(Stdio::piped());
    let run = Run::remote(&command, Source::System, &host.id, Some(&host.name));
    crate::ssh_credentials::redact_host_secret(&run, host);
    run.redact_secret(password);
    let mut child = crate::service::spawn_logged(&mut command, &run)
        .map_err(|e| format!("Could not start SSH: {e}"))?;
    let write_result = if let Some(mut input) = child.stdin.take() {
        input.write_all(password.as_bytes()).and_then(|()| input.write_all(b"\n"))
    } else {
        Ok(())
    };
    let result = child.wait_with_output();
    run.finish(result.as_ref().ok().map(|output| output.status), false);
    let output = result.map_err(|e| format!("SSH failed: {e}"))?;
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        run.line(crate::launcher_logs::Stream::Stdout, line);
    }
    for line in String::from_utf8_lossy(&output.stderr).lines() {
        run.line(crate::launcher_logs::Stream::Stderr, line);
    }
    if output.status.success() {
        return Ok(format!("Remote {action} command accepted."));
    }
    let error = String::from_utf8_lossy(&output.stderr);
    Err(if error.trim().is_empty() {
        write_result.err().map_or_else(
            || format!("Remote {action} could not be confirmed ({})", output.status),
            |e| format!("Could not send sudo credentials: {e}"),
        )
    } else {
        format!("Remote {action} could not be confirmed: {}", error.trim())
    })
}
