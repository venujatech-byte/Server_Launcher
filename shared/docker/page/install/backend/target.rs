//! Construct platform-specific installer commands for the reviewed machine.

use super::Privilege;
use crate::{config::SshRemoteHost, docker::{quote_posix, ssh_engine::{fresh_ssh_command, profile_binding}}};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::process::Command;

pub(in crate::docker::page::install) struct Target(pub(in crate::docker::page::install) Option<SshRemoteHost>);

impl Target {
    pub(in crate::docker::page::install) fn new(host: Option<&SshRemoteHost>) -> Self {
        Self(host.cloned().map(|mut host| {
            host.remote_cwd.clear();
            host.strict_host_key = true;
            host
        }))
    }

    pub(super) fn binding(&self) -> Option<String> {
        self.0.as_ref().map(profile_binding)
    }

    pub(super) fn command(
        &self,
        windows: bool,
        script: &str,
        privilege: Privilege,
        password: bool,
    ) -> Command {
        let args = if windows {
            let encoded = STANDARD.encode(
                script
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>(),
            );
            vec![
                "powershell.exe".into(),
                "-NoProfile".into(),
                "-NonInteractive".into(),
                "-EncodedCommand".into(),
                encoded,
            ]
        } else {
            unix_args(script, privilege, password)
        };
        if let Some(host) = &self.0 {
            let command = if windows {
                args.join(" ")
            } else {
                args.iter()
                    .map(|arg| quote_posix(arg))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            fresh_ssh_command(host, &command)
        } else {
            let mut command = Command::new(&args[0]);
            command.args(&args[1..]);
            #[cfg(windows)]
            crate::commands::hide_console(&mut command);
            command
        }
    }
}

pub(super) fn unix_args(script: &str, privilege: Privilege, password: bool) -> Vec<String> {
    let args = match (privilege, password) {
        (Privilege::Sudo, true) => vec!["sudo", "-S", "-p", "", "--"],
        (Privilege::Sudo, false) => vec!["sudo", "-n", "--"],
        (Privilege::Doas, _) => vec!["doas", "-n", "--"],
        (Privilege::Direct, _) => vec![],
    };
    // With cached credentials or NOPASSWD, sudo may leave its input unread.
    let mut args: Vec<String> = args.into_iter().map(str::to_owned).collect();
    let script = if privilege == Privilege::Sudo && password {
        format!("exec </dev/null\n{script}")
    } else {
        script.to_owned()
    };
    args.extend(["sh".into(), "-ec".into(), script]);
    args
}

#[test]
fn only_password_sudo_isolates_the_installer_from_credential_input() {
    for privilege in [Privilege::Direct, Privilege::Sudo, Privilege::Doas] {
        for password in [false, true] {
            let args = unix_args("docker --version", privilege, password);
            let receives_password = privilege == Privilege::Sudo && password;
            assert_eq!(args.iter().any(|arg| arg == "-S"), receives_password);
            assert_eq!(args.last().unwrap().starts_with("exec </dev/null\n"), receives_password);
        }
    }
}
