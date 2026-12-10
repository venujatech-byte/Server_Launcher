//! Resolve a saved SSH profile to a pinned Unix socket and reuse read connections.

use super::{command::CLEARED_DOCKER_ENV, discovery::output_text, *};
use crate::config::SshRemoteHost;
use std::{process::{Command, Output}, time::Duration};

pub(super) fn profile_binding(host: &SshRemoteHost) -> String {
    use sha2::{Digest, Sha256};

    // This identity is used in memory. Saved sudo preferences keep their original key.
    let mut digest = Sha256::new();
    digest.update(crate::ssh_credentials::binding(host));
    for value in [host.key_path.as_str(), host.credential_ref.as_deref().unwrap_or_default(), host.password.as_str()] {
        digest.update((value.len() as u64).to_le_bytes());
        digest.update(value.as_bytes());
    }
    digest.update([u8::from(host.use_agent), u8::from(host.strict_host_key)]);
    format!("{:x}", digest.finalize())
}

pub(super) const STATUS_FORMAT: &str = r#"{"ServerVersion":{{json .ServerVersion}},"OSType":{{json .OSType}},"Architecture":{{json .Architecture}},"SecurityOptions":{{json .SecurityOptions}}}"#;

pub(super) fn remote_context_command() -> String {
    format!(
        r#"unset {}
endpoint=$(docker context inspect --format {}) || exit "$?"
case "$endpoint" in
    unix:///?*) ;;
    *) printf '%s\n' 'Remote Docker context must point to a local Unix socket' >&2; exit 1 ;;
esac
printf '%s\n' "$endpoint"
exec docker --host "$endpoint" info --format {}"#,
        CLEARED_DOCKER_ENV.join(" "),
        quote_posix("{{.Endpoints.docker.Host}}"),
        quote_posix(STATUS_FORMAT),
    )
}

pub fn remote_docker_command(command: &DockerCommand) -> String {
    format!(
        "unset {}; exec {}",
        CLEARED_DOCKER_ENV.join(" "),
        command.to_posix_shell()
    )
}

pub(super) fn split_remote_discovery(output: &[u8]) -> Option<(EngineTarget, usize)> {
    let line_end = output.iter().position(|&byte| byte == b'\n')?;
    let endpoint = std::str::from_utf8(&output[..line_end]).ok()?;
    let path = endpoint.strip_prefix("unix:///")?;
    if path.is_empty() || path.chars().any(char::is_control) {
        return None;
    }
    Some((EngineTarget::endpoint(endpoint).ok()?, line_end + 1))
}

#[derive(Debug, PartialEq, Eq)]
pub enum SshDockerFailure {
    Transport(String),
    Docker(ProbeFailure),
}

pub(super) type RemoteStatus = Result<serde_json::Value, SshDockerFailure>;

#[derive(Clone)]
pub struct SshEngine {
    pub(super) host: SshRemoteHost,
    pub(super) endpoint: EngineTarget,
    query: QuerySession,
}

#[derive(Clone, Default)]
pub(super) struct QuerySession {
    #[cfg(unix)]
    socket: Option<std::sync::Arc<QuerySocket>>,
}

impl QuerySession {
    pub(super) fn new() -> Self {
        #[cfg(unix)]
        return Self {
            socket: tempfile::Builder::new().prefix("sl-docker-").tempdir_in("/tmp")
                .ok().map(|dir| std::sync::Arc::new(QuerySocket(Some(dir)))),
        };
        #[cfg(not(unix))]
        Self::default()
    }

    pub(super) fn path(&self) -> Option<std::path::PathBuf> {
        #[cfg(unix)]
        return self.socket.as_deref()?.0.as_ref().map(|dir| dir.path().join("ssh"));
        #[cfg(not(unix))]
        None
    }
}

#[cfg(unix)]
struct QuerySocket(Option<tempfile::TempDir>);

#[cfg(unix)]
impl Drop for QuerySocket {
    fn drop(&mut self) {
        let Some(directory) = self.0.take() else { return };
        let path = directory.path().join("ssh");
        if path.exists() {
            // Ask the private master to exit before unlinking its socket.
            let mut command = Command::new("ssh");
            command.args(["-F", "/dev/null", "-S"]).arg(path)
                .args(["-O", "exit", "--", "docker-control"]);
            let _ = std::thread::Builder::new().name("docker-ssh-close".into()).spawn(move || {
                let _ = crate::remote::docker_process_output(command, Duration::from_secs(2), None, None);
                drop(directory);
            });
        }
    }
}

impl SshEngine {
    pub(super) fn discover(
        mut host: SshRemoteHost,
        query: QuerySession,
    ) -> Result<(Self, RemoteStatus), SshDockerFailure> {
        host.remote_cwd.clear();
        let socket = query.path();
        let command = ssh_query_command(&host, &remote_context_command(), socket.as_deref());
        let (mut output, uses_sshpass) = capture_probe(command, &host)?;
        let Some((endpoint, status_start)) = split_remote_discovery(&output.stdout) else {
            checked_output(output, uses_sshpass)?;
            return Err(SshDockerFailure::Docker(ProbeFailure::CommandFailed(
                "Remote Docker did not report a local Unix socket.".into(),
            )));
        };
        // Preserve the verified endpoint for a sudo retry if direct access was denied.
        output.stdout = output.stdout.split_off(status_start);
        let status = checked_output(output, uses_sshpass)
            .and_then(|bytes| super::parse_json_output(&bytes).map_err(SshDockerFailure::Docker));
        Ok((Self { host, endpoint, query }, status))
    }

    pub fn probe(&self, operation: &str, args: &[&str]) -> Result<Vec<u8>, SshDockerFailure> {
        let command = DockerCommand::new(&self.endpoint, operation).args(args.iter().copied());
        self.probe_script(&remote_docker_command(&command))
    }

    pub(super) fn probe_script(&self, script: &str) -> Result<Vec<u8>, SshDockerFailure> {
        docker_probe(remote_query_command(self, script), &self.host)
    }
}

pub(super) fn ssh_query_command(
    host: &SshRemoteHost,
    request: &str,
    socket: Option<&std::path::Path>,
) -> Command {
    #[cfg(unix)]
    if let Some(socket) = socket {
        return crate::remote::build_docker_cached_ssh_command(host, request, socket);
    }
    #[cfg(not(unix))]
    let _ = socket;
    crate::remote::build_docker_binary_ssh_command(host, request)
}

pub(super) fn remote_binary_command(engine: &SshEngine, script: &str) -> Command {
    sudo::ssh_command(script, &engine.endpoint.access, |request| {
        crate::remote::build_docker_binary_ssh_command(&engine.host, request)
    })
}

pub(super) fn remote_query_command(engine: &SshEngine, script: &str) -> Command {
    let socket = engine.query.path();
    sudo::ssh_command(script, &engine.endpoint.access, |request| {
        ssh_query_command(&engine.host, request, socket.as_deref())
    })
}

fn docker_probe(command: Command, host: &SshRemoteHost) -> Result<Vec<u8>, SshDockerFailure> {
    let (output, uses_sshpass) = capture_probe(command, host)?;
    checked_output(output, uses_sshpass)
}

fn capture_probe(command: Command, host: &SshRemoteHost) -> Result<(Output, bool), SshDockerFailure> {
    let uses_sshpass = command.get_program() == "sshpass" || command.get_args().nth(1).is_some_and(|arg| arg == "sshpass");
    let output = crate::remote::docker_ssh_probe_output(host, command, Duration::from_secs(15))
        .map_err(remote_capture_failure)?;
    Ok((output, uses_sshpass))
}

pub(super) fn remote_capture_failure(error: std::io::Error) -> SshDockerFailure {
    if error.kind() == std::io::ErrorKind::FileTooLarge {
        SshDockerFailure::Docker(super::discovery::output_limit_failure())
    } else {
        SshDockerFailure::Transport(error.to_string())
    }
}

fn checked_output(output: Output, uses_sshpass: bool) -> Result<Vec<u8>, SshDockerFailure> {
    match output.status.code() {
        Some(0) => Ok(output.stdout),
        Some(255) | None => Err(SshDockerFailure::Transport(output_text(&output))),
        Some(1..=7)
            if uses_sshpass && String::from_utf8_lossy(&output.stderr).contains("sshpass:") =>
        {
            Err(SshDockerFailure::Transport(output_text(&output)))
        }
        Some(127) => Err(SshDockerFailure::Docker(ProbeFailure::CliMissing)),
        _ => Err(SshDockerFailure::Docker(classify_probe_failure(
            &output_text(&output),
        ))),
    }
}
