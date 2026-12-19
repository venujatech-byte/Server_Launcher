use std::io::{self, Write};
use std::process::Child;

use crate::config::SshRemoteHost;
use crate::remote::shell_quote;
use zeroize::Zeroizing;

const SETUP: &str = include_str!("remote/sudo_script.sh");

pub(super) struct RemoteSudo(Zeroizing<String>);

impl RemoteSudo {
    pub(super) fn for_script(
        host: &SshRemoteHost,
        supplied: Option<&str>,
        script: &str,
    ) -> Result<Option<Self>, &'static str> {
        if !super::script_requires_sudo(script) {
            return Ok(None);
        }
        #[cfg(target_os = "linux")]
        let protected = if supplied.is_none() {
            crate::ssh_credentials::protected_password(host).transpose()
                .map_err(|_| "Protected SSH credential unavailable for remote sudo.")?
        } else { None };
        #[cfg(not(target_os = "linux"))]
        let protected: Option<Zeroizing<String>> = None;
        let password = protected.unwrap_or_else(|| Zeroizing::new(supplied.unwrap_or_else(|| host.password.trim()).to_owned()));
        if password.is_empty() {
            return Ok(None);
        }
        crate::remote::validate_password_line(&password)?;
        Ok(Some(Self(password)))
    }

    pub(super) fn command(&self, shell: &str, script: &str) -> String {
        format!(
            "sh -c {} sl-sudo {} {}",
            shell_quote(SETUP),
            shell_quote(shell),
            shell_quote(script),
        )
    }

    pub(super) fn redact(&self, run: &crate::launcher_logs::Run) {
        run.redact_secret(&self.0);
    }

    pub(super) fn send(&self, child: &mut Child) -> io::Result<()> {
        let mut writer = child.stdin.take().ok_or_else(|| {
            io::Error::new(io::ErrorKind::BrokenPipe, "Missing remote script credential pipe")
        })?;
        writer.write_all(self.0.as_bytes())?;
        writer.write_all(b"\n")?;
        // Closing the pipe is how the receiver knows there is no more data.
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn launch_command_does_not_embed_the_password() {
    let credential = RemoteSudo(Zeroizing::new("private synthetic fixture ' password".to_owned()));
    let command = credential.command("bash", "sudo true");
    assert!(!command.contains(credential.0.as_str()));
    assert!(command.contains("sudo true"));
}
