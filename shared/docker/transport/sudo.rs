//! Keep elevated Docker access separate from direct access and handle its password input.

use std::io::{self, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use zeroize::Zeroizing;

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
        let mut command = match self {
            Self::Direct => super::command::docker_cli(),
            Self::Sudo => {
                let mut command = Command::new("sudo");
                command.args(["-n", "--", "docker"]);
                command
            }
            Self::Password(_) => {
                let mut command = Command::new("sh");
                command
                    .arg("-c")
                    .arg(password_script(r#"sudo -A -k -- docker "$@""#))
                    .arg("server-launcher-docker-sudo");
                command
            }
        };
        self.attach(&mut command);
        command
    }

    fn attach(&self, command: &mut Command) {
        // EOF fails closed at the shell read if the credential pipe cannot be created.
        command.stdin(self.input(None::<std::fs::File>).unwrap_or_else(|_| Stdio::null()));
    }

    pub(in crate::docker) fn input<T>(&self, payload: Option<T>) -> io::Result<Stdio>
    where
        T: io::Read + Into<Stdio> + Send + 'static,
    {
        let Self::Password(secret) = self else {
            return Ok(payload.map_or_else(Stdio::null, Into::into));
        };
        let (reader, mut writer) = io::pipe()?;
        // A short credential fits even the POSIX minimum PIPE_BUF before spawn.
        if payload.is_none() && secret.value().len() < 512 {
            writeln!(writer, "{}", secret.value())?;
        } else {
            let secret = secret.clone();
            std::thread::Builder::new().name("docker-input".into()).spawn(move || {
                writeln!(writer, "{}", secret.value())?;
                drop(secret);
                if let Some(mut payload) = payload {
                    // The payload may contain a registry token or environment values.
                    let mut buffer = Zeroizing::new([0u8; 16384]);
                    loop {
                        let n = match payload.read(&mut *buffer) {
                            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                            result => result?,
                        };
                        if n == 0 {
                            break;
                        }
                        writer.write_all(&buffer[..n])?;
                    }
                }
                Ok::<_, io::Error>(())
            })?;
        }
        Ok(reader.into())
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
    let mut command = match access {
        Access::Password(_) => connect(&password_script(script)),
        _ => connect(script),
    };
    access.attach(&mut command);
    command
}

fn password_script(script: &str) -> String {
    format!(
        r#"set +x
set +a
unset sl_password
IFS= read -r sl_password || {{ echo 'Missing sudo credential input' >&2; exit 1; }}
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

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
    fn credentials_are_absent_from_command_arguments_and_environment() {
        let access = Access::Password(Secret::new(Zeroizing::new("test-fixture".into())).unwrap());
        let remote = ssh_command("docker", &access, |script| {
            let mut ssh = Command::new("ssh");
            ssh.arg(script);
            ssh
        });
        for command in [access.local_command(), remote] {
            assert!(!command.get_args().any(|arg| arg.to_string_lossy().contains("test-fixture")));
            assert!(command.get_envs().all(|(_, value)| value.is_none()));
        }
    }

    #[cfg(unix)]
    #[test]
    fn password_only_commands_close_stdin_after_the_first_line() {
        let access = Access::Password(Secret::new(Zeroizing::new("fixture".into())).unwrap());
        let output = ssh_command("cat", &access, |script| {
            let mut shell = Command::new("sh");
            shell.args(["-c", script]);
            shell
        }).output().unwrap();
        assert!(output.status.success());
        assert!(output.stdout.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn the_remote_askpass_and_docker_input_use_separate_channels() {
        let stage = tempfile::tempdir().unwrap();
        let access = Access::Password(Secret::new(Zeroizing::new("p $ & !".into())).unwrap());
        let archive = [0, 1, 255, 10, 3];
        let (reader, mut writer) = io::pipe().unwrap();
        writer.write_all(&archive).unwrap();
        drop(writer);
        let output = Command::new("sh")
            .arg("-c")
            .arg(password_script(
                r#"test -z "$SERVER_LAUNCHER_DOCKER_SUDO_PASSWORD" || exit 8
test -z "$sl_password" || exit 8
test "$("$SUDO_ASKPASS")" = 'p $ & !' || exit 9
if "$SUDO_ASKPASS"; then exit 10; fi
cat"#,
            ))
            .env("TMPDIR", stage.path())
            .stdin(access.input(Some(reader)).unwrap())
            .stdout(Stdio::piped())
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, archive);
        assert_eq!(stage.path().read_dir().unwrap().count(), 0);
    }
}
