//! Keep elevated Docker access separate from direct access and handle its password input.

use std::ffi::OsStr;
use std::io::{self, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use zeroize::{Zeroize, Zeroizing};

const PASSWORD_ENV: &str = "SERVER_LAUNCHER_DOCKER_SUDO_PASSWORD";
const PIPE_ARG: &str = "--docker-sudo-ssh";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::docker) enum Access {
    #[default]
    Direct,
    Sudo,
    Password(Secret),
}

#[derive(Clone)]
pub(in crate::docker) struct Secret(Arc<Zeroizing<String>>);

impl Secret {
    pub(in crate::docker) fn new(value: Zeroizing<String>) -> Option<Self> {
        if value.is_empty() || value.contains(['\n', '\r', '\0']) {
            return None;
        }
        Some(Self(Arc::new(value)))
    }

    fn value(&self) -> &str {
        self.0.as_str()
    }
}

impl PartialEq for Secret {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Secret {}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}

impl Access {
    pub(in crate::docker) fn local_command(&self) -> Command {
        match self {
            Self::Direct => super::command::docker_cli(),
            Self::Sudo => {
                let mut command = Command::new("sudo");
                command.args(["-n", "--", "docker"]);
                command
            }
            Self::Password(secret) => {
                let mut command = Command::new("sh");
                command
                    .arg("-c")
                    .arg(askpass_script(r#"sudo -A -k -- docker "$@""#))
                    .arg("server-launcher-docker-sudo")
                    .env(PASSWORD_ENV, secret.value());
                command
            }
        }
    }

    pub(in crate::docker) fn shell_prefix(&self, interactive: bool) -> &'static str {
        match (self, interactive) {
            (Self::Direct, _) => "",
            (Self::Sudo, _) => "sudo -n -- ",
            (Self::Password(_), true) => "sudo -- ",
            (Self::Password(_), false) => "sudo -A -k -- ",
        }
    }
}

pub(in crate::docker) fn socket_denied(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    error.contains("docker.sock")
        || error.contains("docker daemon socket")
        || error.contains("docker api at unix://")
        || error.contains("dial unix ")
}

pub(in crate::docker) fn ssh_command(
    script: &str,
    access: &Access,
    connect: impl FnOnce(&str) -> Command,
) -> Command {
    let Access::Password(secret) = access else {
        return connect(script);
    };
    let remote = password_script(script);
    let ssh = connect(&remote);
    let mut command = Command::new(std::env::current_exe().unwrap_or_default());
    command
        .arg(PIPE_ARG)
        .arg(ssh.get_program())
        .args(ssh.get_args());
    for (name, value) in ssh.get_envs() {
        if let Some(value) = value {
            command.env(name, value);
        } else {
            command.env_remove(name);
        }
    }
    command.env(PASSWORD_ENV, secret.value());
    #[cfg(windows)]
    crate::commands::hide_console(&mut command);
    command
}

fn password_script(script: &str) -> String {
    // Consume the credential before sudo starts so Docker receives only its payload.
    format!(
        "set +x\nIFS= read -r {PASSWORD_ENV} || exit 1\n{}",
        askpass_script(script)
    )
}

fn askpass_script(script: &str) -> String {
    format!(
        r#"set +x
set +a
unset sl_password
sl_password="${{{PASSWORD_ENV}}}"
unset {PASSWORD_ENV}
umask 077
askpass_dir=$(mktemp -d "${{TMPDIR:-/tmp}}/server-launcher-askpass.XXXXXXXX") || exit 1
trap 'rm -f -- "$askpass_dir/askpass" "$askpass_dir/askpass.used" "$askpass_dir/password"; rmdir -- "$askpass_dir"' 0
trap 'exit 125' HUP INT TERM
askpass="$askpass_dir/askpass"
printf '%s\n' '#!/bin/sh' 'umask 077' 'set -C' ': > "$0.used" 2>/dev/null || exit 1' \
    'IFS= read -r password < "${{0%/*}}/password" || exit 1' 'printf "%s\n" "$password"' > "$askpass" || exit 1
chmod 700 "$askpass" || exit 1
mkfifo -m 600 "$askpass_dir/password" || exit 1
# Keep the FIFO open until sudo exits, even when NOPASSWD skips askpass.
exec 3<>"$askpass_dir/password" || exit 1
exec 4>"$askpass_dir/password" || exit 1
printf '%s\n' "$sl_password" >&4 3>&- &
exec 4>&-
unset sl_password
export SUDO_ASKPASS="$askpass"
(
{script}
) 3>&-
"#,
    )
}

// This runs before launcher initialization, with the password outside the SSH arguments.
pub(crate) fn dispatch() {
    if std::env::args_os().nth(1).as_deref() != Some(OsStr::new(PIPE_ARG)) {
        return;
    }
    let Some(secret) = std::env::var_os(PASSWORD_ENV) else {
        std::process::exit(1);
    };
    let secret = Zeroizing::new(secret.into_encoded_bytes());
    std::process::exit(proxy_ssh(secret).unwrap_or(1));
}

fn write_password(mut output: impl Write, password: &mut [u8]) -> io::Result<()> {
    let sent = output.write_all(password);
    password.zeroize();
    sent?;
    output.write_all(b"\n")?;
    output.flush()
}

fn proxy_ssh(mut password: Zeroizing<Vec<u8>>) -> io::Result<i32> {
    let mut argv = std::env::args_os().skip(2);
    let program = argv
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing SSH command"))?;
    let mut command = Command::new(program);
    command
        .args(argv)
        .env_remove(PASSWORD_ENV)
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    #[cfg(windows)]
    crate::commands::hide_console(&mut command);
    let mut child = command.spawn()?;
    #[cfg(windows)]
    let _job = crate::remote_desktop::tunnel::kill_on_close_job(&child).inspect_err(|_| {
        let _ = child.kill();
        let _ = child.wait();
    })?;
    start_proxy_input(&mut child, &mut password)?;
    Ok(child.wait()?.code().unwrap_or(255))
}

fn start_proxy_input(child: &mut std::process::Child, password: &mut [u8]) -> io::Result<()> {
    child.stdin.take()
        .ok_or_else(|| io::Error::other("SSH input pipe is missing"))
        .and_then(|mut input| {
            write_password(&mut input, password)?;
            std::thread::Builder::new().spawn(move || {
                let _ = io::copy(&mut io::stdin().lock(), &mut input);
            })?;
            Ok(())
        })
        .inspect_err(|_| {
            let _ = child.kill();
            let _ = child.wait();
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elevated_command_preserves_the_explicit_socket() {
        let mut target =
            crate::docker::EngineTarget::endpoint("unix:///var/run/docker.sock").unwrap();
        target.access = Access::Sudo;
        let docker = crate::docker::DockerCommand::new(&target, "info");
        let local = docker.to_command();
        assert_eq!(local.get_program(), "sudo");
        assert_eq!(
            local.get_args().collect::<Vec<_>>(),
            [
                "-n",
                "--",
                "docker",
                "--host",
                "unix:///var/run/docker.sock",
                "info"
            ]
            .map(OsStr::new),
        );
        assert!(docker.to_posix_shell().starts_with("sudo -n -- 'docker'"));
    }

    #[test]
    fn only_docker_socket_denials_are_eligible() {
        assert!(socket_denied("permission denied while trying to connect to the docker API at unix:///var/run/docker.sock"));
        assert!(!socket_denied(
            "open /home/user/.docker/config.json: permission denied"
        ));
        assert!(!socket_denied(
            "sudo: user is not allowed to execute docker"
        ));
    }

    #[test]
    fn password_buffer_is_wiped_even_if_the_pipe_rejects_the_write() {
        let mut password = *b"test";
        let mut sent = Vec::new();
        write_password(&mut sent, &mut password).unwrap();
        assert_eq!(sent, b"test\n");
        assert_eq!(password, [0; 4]);

        let mut password = *b"test";
        assert!(write_password(&mut [0u8; 1][..], &mut password).is_err());
        assert_eq!(password, [0; 4]);
    }

    #[cfg(unix)]
    #[test]
    fn failed_proxy_input_setup_reaps_the_ssh_child() {
        let mut child = Command::new("sleep").arg("30").stdin(Stdio::null()).spawn().unwrap();
        assert!(start_proxy_input(&mut child, &mut [1]).is_err());
        assert!(child.try_wait().unwrap().is_some());
    }

    #[cfg(unix)]
    #[test]
    fn the_remote_askpass_and_docker_input_use_separate_channels() {
        let stage = tempfile::tempdir().unwrap();
        let mut child = Command::new("sh")
            .arg("-c")
            .arg(password_script(
                r#"test -z "$SERVER_LAUNCHER_DOCKER_SUDO_PASSWORD" || exit 8
test -z "$sl_password" || exit 8
test "$("$SUDO_ASKPASS")" = 'p $ & !' || exit 9
if "$SUDO_ASKPASS"; then exit 10; fi
cat"#,
            ))
            .env("TMPDIR", stage.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut password = *b"p $ & !";
        write_password(&mut input, &mut password).unwrap();
        let archive = [0, 1, 255, 10, 3];
        input.write_all(&archive).unwrap();
        drop(input);
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, archive);
        assert_eq!(stage.path().read_dir().unwrap().count(), 0);
    }
}
