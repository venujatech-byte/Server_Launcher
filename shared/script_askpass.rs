// Keep the password as data and expose only the askpass program's path to sudo.
use std::path::PathBuf;
#[cfg(unix)]
use crate::launcher_logs::{Run, Source};
#[cfg(unix)]
use std::process::{Command, Stdio};

pub(super) fn setup(password: Option<&str>) -> Option<(PathBuf, PathBuf)> {
    let password = password.filter(|value| !value.is_empty())?;
    #[cfg(unix)]
    {
        let (dir, askpass) = prepare(password).ok()?;
        Some((dir.keep(), askpass))
    }
    #[cfg(not(unix))]
    {
        let _ = password;
        None
    }
}

#[cfg(unix)]
fn prepare(password: &str) -> std::io::Result<(tempfile::TempDir, PathBuf)> {
    use std::{fs::{OpenOptions, Permissions}, io::Write, os::unix::fs::{OpenOptionsExt, PermissionsExt}};
    let dir = tempfile::Builder::new()
        .prefix(".sl_askpass_")
        .permissions(Permissions::from_mode(0o700))
        .tempdir()?;
    let path = dir.path();
    let mut data = OpenOptions::new().write(true).create_new(true).mode(0o600).open(path.join("password"))?;
    data.write_all(password.as_bytes())?;
    data.write_all(b"\n")?;

    let mut askpass = OpenOptions::new().write(true).create_new(true).mode(0o700).open(path.join("askpass"))?;
    askpass.write_all(b"#!/bin/sh\nexec cat \"${0%/*}/password\"\n")?;
    let sudo = which_sudo().unwrap_or_else(|| "/usr/bin/sudo".to_owned());
    let mut wrapper = OpenOptions::new().write(true).create_new(true).mode(0o700).open(path.join("sudo"))?;
    writeln!(wrapper, "#!/bin/sh\nexport SUDO_ASKPASS=\"${{0%/*}}/askpass\"\nexec \"{sudo}\" -A \"$@\"")?;
    let askpass = path.join("askpass");
    Ok((dir, askpass))
}

pub fn which_sudo() -> Option<String> {
    for p in &["/usr/bin/sudo", "/bin/sudo", "/usr/local/bin/sudo", "/run/wrappers/bin/sudo"] {
        if std::path::Path::new(p).exists() {
            return Some(p.to_string());
        }
    }
    None
}

/// Detects whether a script body contains invocations of sudo, pkexec, or doas.
pub fn script_requires_sudo(script_body: &str) -> bool {
    for line in script_body.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }

        let mut in_quote = None;
        let mut current_token = String::new();
        let mut tokens = Vec::new();

        for c in trimmed.chars() {
            if let Some(q) = in_quote {
                if c == q {
                    in_quote = None;
                }
            } else if c == '"' || c == '\'' {
                in_quote = Some(c);
            } else if c.is_whitespace() || c == ';' || c == '&' || c == '|' || c == '(' || c == ')' || c == '`' {
                if !current_token.is_empty() {
                    tokens.push(std::mem::take(&mut current_token));
                }
            } else {
                current_token.push(c);
            }
        }
        if !current_token.is_empty() {
            tokens.push(current_token);
        }

        for token in tokens {
            if token == "sudo" || token.ends_with("/sudo") || token == "pkexec" || token == "doas" {
                return true;
            }
        }
    }
    false
}

/// Checks whether local `sudo` requires authentication by running `sudo -n true`.
/// Returns true if password is required (or sudo fails), false if credentials are cached/passwordless.
pub fn check_local_sudo_needs_password() -> bool {
    #[cfg(unix)]
    {
        let output = crate::service::logged_output(Command::new("sudo").args(["-n", "true"]), Source::System, None);
        match output {
            Ok(out) => !out.status.success(),
            Err(_) => true,
        }
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Attempts to validate a sudo password locally using `sudo -S -k -v`.
pub fn validate_local_sudo_password(password: &str) -> Result<(), String> {
    if password.is_empty() {
        return Err("Password cannot be empty.".to_string());
    }

    #[cfg(unix)]
    {
        use std::io::Write;

        let mut command = Command::new("sudo");
        command.args(["-S", "-k", "-v"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let run = Run::new(&command, Source::System, None);
        run.redact_secret(password);
        let mut child = crate::service::spawn_logged(&mut command, &run)
            .map_err(|e| format!("Failed to invoke sudo: {e}"))?;

        if let Some(mut stdin) = child.stdin.take() {
            let _ = writeln!(stdin, "{}", password);
        }

        let result = child.wait_with_output();
        run.finish(result.as_ref().ok().map(|output| output.status), false);
        let output = result.map_err(|e| format!("Wait failed: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            let stderr_str = String::from_utf8_lossy(&output.stderr);
            if stderr_str.contains("incorrect password")
                || stderr_str.contains("authentication failure")
                || stderr_str.contains("Sorry, try again")
                || stderr_str.contains("Password:")
            {
                Err("Incorrect sudo password. Please try again.".to_string())
            } else if stderr_str.contains("no new privileges") {
                // In restricted sandbox/container environment, allow execution to proceed
                Ok(())
            } else {
                let msg = stderr_str.trim();
                if msg.is_empty() {
                    Err("Sudo authentication failed.".to_string())
                } else {
                    Err(msg.to_string())
                }
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = password;
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn local_askpass_keeps_test_credentials_in_owner_only_data() {
        let synthetic = "dummy test-only ' credential";
        let (dir, program) = prepare(synthetic).unwrap();
        let data = dir.path().join("password");
        assert_eq!(fs::read_to_string(&data).unwrap(), format!("{synthetic}\n"));
        assert!(!fs::read_to_string(program).unwrap().contains(synthetic));
        assert!(!fs::read_to_string(dir.path().join("sudo")).unwrap().contains(synthetic));
        assert_eq!(fs::metadata(data).unwrap().permissions().mode() & 0o077, 0);
        assert_eq!(fs::metadata(dir.path()).unwrap().permissions().mode() & 0o077, 0);
    }
}
