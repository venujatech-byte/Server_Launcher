//! Resolve a saved SSH profile to a pinned Unix socket and reuse read connections.

use super::{command::CLEARED_DOCKER_ENV, discovery::output_text, *};
use crate::config::SshRemoteHost;
use std::{process::Command, time::Duration};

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

pub(super) fn remote_context_command() -> String {
    format!(
        "unset {}; exec docker context inspect --format {}",
        CLEARED_DOCKER_ENV.join(" "),
        quote_posix("{{json .Endpoints.docker}}"),
    )
}

pub fn remote_docker_command(command: &DockerCommand) -> String {
    format!(
        "unset {}; exec {}",
        CLEARED_DOCKER_ENV.join(" "),
        command.to_posix_shell()
    )
}

pub fn parse_remote_docker_endpoint(output: &str) -> Result<EngineTarget, String> {
    let value: serde_json::Value = serde_json::from_str(output.trim())
        .map_err(|error| format!("Invalid Docker context endpoint: {error}"))?;
    let endpoint = value["Host"]
        .as_str()
        .filter(|endpoint| {
            endpoint
                .strip_prefix("unix:///")
                .is_some_and(|path| !path.is_empty() && !path.contains(['\n', '\r', '\0']))
        })
        .ok_or_else(|| "Remote Docker context must point to a local Unix socket".to_owned())?;
    EngineTarget::endpoint(endpoint).map_err(str::to_owned)
}

pub(super) fn discover_remote_docker_target(
    run: impl FnOnce(&str) -> Result<String, SshDockerFailure>,
) -> Result<EngineTarget, SshDockerFailure> {
    let endpoint = run(&remote_context_command())?;
    parse_remote_docker_endpoint(&endpoint)
        .map_err(|message| SshDockerFailure::Docker(ProbeFailure::CommandFailed(message)))
}

#[derive(Debug, PartialEq, Eq)]
pub enum SshDockerFailure {
    Transport(String),
    Docker(ProbeFailure),
}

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
    pub(super) fn discover(mut host: SshRemoteHost, query: QuerySession) -> Result<Self, SshDockerFailure> {
        host.remote_cwd.clear();
        let socket = query.path();
        let endpoint = discover_remote_docker_target(|request| {
            docker_probe(ssh_query_command(&host, request, socket.as_deref()), &host)
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        })?;
        Ok(Self { host, endpoint, query })
    }

    pub fn probe(&self, operation: &str, args: &[&str]) -> Result<Vec<u8>, SshDockerFailure> {
        let command = DockerCommand::new(&self.endpoint, operation).args(args.iter().copied());
        docker_probe(remote_query_command(self, &remote_docker_command(&command)), &self.host)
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
    let uses_sshpass = command.get_program() == "sshpass" || command.get_args().nth(1).is_some_and(|arg| arg == "sshpass");
    let output = crate::remote::ssh_probe_output(Some(host), command, Duration::from_secs(15))
        .map_err(|error| SshDockerFailure::Transport(error.to_string()))?;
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
