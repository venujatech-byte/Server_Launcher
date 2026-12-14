use std::io::{self, Write};
use std::process::Child;

use crate::config::SshRemoteHost;
use crate::remote::shell_quote;

const SETUP: &str = include_str!("remote/sudo_script.sh");

pub(super) struct RemoteSudo<'a>(&'a str);

impl<'a> RemoteSudo<'a> {
    pub(super) fn for_script(
        host: &'a SshRemoteHost,
        supplied: Option<&'a str>,
        script: &str,
    ) -> Result<Option<Self>, &'static str> {
        let password = supplied.unwrap_or_else(|| host.password.trim());
        if password.is_empty() || !super::script_requires_sudo(script) {
            return Ok(None);
        }
        if password.len() > 1023 || password.contains(['\r', '\n', '\0']) {
            return Err("Remote sudo requires a single-line password of at most 1023 bytes.");
        }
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
        run.redact_secret(self.0);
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
    let credential = RemoteSudo("private synthetic fixture ' password");
    let command = credential.command("bash", "sudo true");
    assert!(!command.contains(credential.0));
    assert!(command.contains("sudo true"));
}
