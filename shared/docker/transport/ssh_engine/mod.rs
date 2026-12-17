//! Resolve a saved SSH profile to a pinned Unix socket and reuse read connections.

use crate::docker::{command::CLEARED_DOCKER_ENV, *};
use crate::config::SshRemoteHost;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{process::Command, sync::atomic::AtomicBool, time::Duration};

mod probe;
use probe::{bounded_probe, checked_output, probe_script};
#[cfg(test)]
pub(in crate::docker) use probe::remote_capture_failure;

pub(in crate::docker) fn profile_binding(host: &SshRemoteHost) -> String {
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

pub(in crate::docker) const STATUS_FORMAT: &str = r#"{"ServerVersion":{{json .ServerVersion}},"OSType":{{json .OSType}},"Architecture":{{json .Architecture}},"SecurityOptions":{{json .SecurityOptions}}}"#;

// A version check verifies the daemon without gathering the full system-info payload.
pub(in crate::docker) const REMOTE_STATUS_FORMAT: &str =
    r#"{{with .Server}}{"ServerVersion":{{json .Version}},"OSType":{{json .Os}},"Architecture":{{json .Arch}}}{{end}}"#;
pub(in crate::docker) const READ_TIMEOUT_MESSAGE: &str =
    "SSH connected, but the Docker Engine did not finish the read in time.";
pub(in crate::docker) const SSH_START_TIMEOUT_MESSAGE: &str =
    "SSH did not confirm that the remote Docker probe started before its deadline.";

pub(in crate::docker) fn remote_context_command() -> String {
    format!(
        r#"unset {}
endpoint=$(docker context inspect --format {}) || exit "$?"
case "$endpoint" in
    unix:///?*) ;;
    *) printf '%s\n' 'Remote Docker context must point to a local Unix socket' >&2; exit 1 ;;
esac
printf '%s\n' "$endpoint"
exec docker --host "$endpoint" version --format {}"#,
        CLEARED_DOCKER_ENV.join(" "),
        quote_posix("{{.Endpoints.docker.Host}}"),
        quote_posix(REMOTE_STATUS_FORMAT),
    )
}

pub fn remote_docker_command(command: &DockerCommand) -> String {
    format!(
        "unset {}; exec {}",
        CLEARED_DOCKER_ENV.join(" "),
        command.to_posix_shell()
    )
}

pub(in crate::docker) fn split_remote_discovery(output: &[u8]) -> Option<(EngineTarget, usize)> {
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
    StartupTimeout,
    ReadTimeout,
    Docker(ProbeFailure),
}

pub(in crate::docker) type RemoteStatus = Result<serde_json::Value, SshDockerFailure>;

#[derive(Clone)]
pub struct SshEngine {
    pub(in crate::docker) host: SshRemoteHost,
    pub(in crate::docker) endpoint: EngineTarget,
    pub(in crate::docker) platform: Option<std::sync::Arc<(String, String)>>,
    query: QuerySession,
}

#[derive(Clone, Default)]
pub(in crate::docker) struct QuerySession {
    #[cfg(unix)]
    socket: Option<std::sync::Arc<QuerySocket>>,
}

impl QuerySession {
    pub(in crate::docker) fn new() -> Self {
        #[cfg(unix)]
        return Self {
            socket: tempfile::Builder::new().prefix("sl-docker-")
                .permissions(std::fs::Permissions::from_mode(0o700)).tempdir_in("/tmp")
                .ok().map(|dir| std::sync::Arc::new(QuerySocket(Some(dir)))),
        };
        #[cfg(not(unix))]
        Self::default()
    }

    pub(in crate::docker) fn path(&self) -> Option<std::path::PathBuf> {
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
                command.stdin(std::process::Stdio::null());
                let _ = crate::docker::transport::capture::output(command, Duration::from_secs(2), None, None);
                drop(directory);
            });
        }
    }
}

impl SshEngine {
    pub(in crate::docker) fn discover(
        mut host: SshRemoteHost,
        query: QuerySession,
        cancel: &AtomicBool,
    ) -> Result<(Self, RemoteStatus), SshDockerFailure> {
        host.remote_cwd.clear();
        let socket = query.path();
        let request = probe_script(&remote_context_command());
        let (mut output, uses_sshpass) = bounded_probe(&host, Duration::from_secs(12), Some(cancel), true, |fresh| {
            ssh_read_command(&host, &request, socket.as_deref(), fresh)
        })?;
        let Some((endpoint, status_start)) = split_remote_discovery(&output.stdout) else {
            checked_output(output, uses_sshpass)?;
            return Err(SshDockerFailure::Docker(ProbeFailure::CommandFailed(
                "Remote Docker did not report a local Unix socket.".into(),
            )));
        };
        // Preserve the verified endpoint for a sudo retry if direct access was denied.
        output.stdout = output.stdout.split_off(status_start);
        let status = checked_output(output, uses_sshpass)
            .and_then(|bytes| crate::docker::parse_json_output(&bytes).map_err(SshDockerFailure::Docker));
        Ok((Self { host, endpoint, query, platform: None }, status))
    }

    pub(in crate::docker) fn probe_with_cancel(
        &self, operation: &str, args: &[&str], cancel: Option<&AtomicBool>,
    ) -> Result<Vec<u8>, SshDockerFailure> {
        let command = DockerCommand::new(&self.endpoint, operation).args(args.iter().copied());
        self.read_script(
            &remote_docker_command(&command),
            crate::docker::discovery::probe_budget(operation, args),
            cancel,
            operation == "version",
        )
    }

    pub(in crate::docker) fn probe_script(
        &self, script: &str, cancel: Option<&AtomicBool>,
    ) -> Result<Vec<u8>, SshDockerFailure> {
        self.read_script(script, Duration::from_secs(35), cancel, false)
    }

    fn read_script(&self, script: &str, budget: Duration, cancel: Option<&AtomicBool>, retry_timeout: bool) -> Result<Vec<u8>, SshDockerFailure> {
        let request = probe_script(script);
        let socket = self.query.path();
        let (output, uses_sshpass) = bounded_probe(&self.host, budget, cancel, retry_timeout, |fresh| {
            sudo::ssh_command(&request, &self.endpoint.access, |request| {
                ssh_read_command(&self.host, request, socket.as_deref(), fresh)
            })
        })?;
        checked_output(output, uses_sshpass)
    }
}

pub(in crate::docker) fn ssh_query_command(
    host: &SshRemoteHost,
    request: &str,
    socket: Option<&std::path::Path>,
) -> Command {
    ssh_read_command(host, request, socket, false)
}

// Installer scans and writes must not inherit an existing multiplexed login.
pub(in crate::docker) fn fresh_ssh_command(host: &SshRemoteHost, request: &str) -> Command {
    ssh_read_command(host, request, None, true)
}

fn ssh_read_command(
    host: &SshRemoteHost,
    request: &str,
    socket: Option<&std::path::Path>,
    fresh: bool,
) -> Command {
    let mut command = crate::remote::ssh_transport(host, 5);
    if fresh {
        command.args(["-o", "ControlMaster=no", "-S", "none"]);
    } else if let Some(socket) = socket {
        command.args([
            "-o", "ControlMaster=auto", "-o", "ControlPersist=120s", "-S",
        ]).arg(socket);
    }
    finish_ssh(command, host, request)
}

pub(in crate::docker) fn remote_build_command(engine: &SshEngine, script: &str) -> Command {
    sudo::ssh_command(script, &engine.endpoint.access, |request| {
        // Keep a busy builder connected through brief stalls without extending probe deadlines.
        let mut command = crate::remote::ssh_transport_with_keepalives(&engine.host, 5, 8);
        command.args(["-o", "ControlMaster=no", "-S", "none"]);
        finish_ssh(command, &engine.host, request)
    })
}

fn finish_ssh(mut command: Command, host: &SshRemoteHost, request: &str) -> Command {
    command.args([
        "-o", "ClearAllForwardings=yes", "-o", "ForwardAgent=no",
        "-o", "ForwardX11=no", "-o", "PermitLocalCommand=no",
    ]);
    if !host.key_path.trim().is_empty() {
        command.args(["-o", "IdentitiesOnly=yes"]);
    }
    command.stdin(std::process::Stdio::null()).args(["-T", "--"]).arg(destination(host)).arg(request);
    #[cfg(windows)]
    crate::commands::hide_console(&mut command);
    command
}

fn destination(host: &SshRemoteHost) -> String {
    format!("{}@{}", host.user.trim(), host.host.trim())
}

pub(crate) fn build_docker_binary_ssh_command(host: &SshRemoteHost, script: &str) -> Command {
    ssh_query_command(host, script, None)
}

// A preview owns its connection and only the forward the user selected.
pub(crate) fn build_docker_forward_command(host: &SshRemoteHost, forward: &str) -> Command {
    let mut command = crate::remote::ssh_transport(host, 5);
    command.args(["-F", "none", "-v", "-N", "-T", "-o", "ExitOnForwardFailure=yes", "-L", forward])
        .arg("--").arg(destination(host));
    #[cfg(windows)]
    crate::commands::hide_console(&mut command);
    command
}

pub(in crate::docker) fn remote_binary_command(engine: &SshEngine, script: &str) -> Command {
    sudo::ssh_command(script, &engine.endpoint.access, |request| {
        build_docker_binary_ssh_command(&engine.host, request)
    })
}

pub(in crate::docker) fn remote_query_command(engine: &SshEngine, script: &str) -> Command {
    let socket = engine.query.path();
    sudo::ssh_command(script, &engine.endpoint.access, |request| {
        ssh_query_command(&engine.host, request, socket.as_deref())
    })
}

#[cfg(unix)]
#[test]
fn streams_reuse_the_private_socket_while_writes_stay_independent() {
    let host = crate::remote::parse_ssh_config_str(
        "Host fixture\n HostName fixture.invalid\n User deploy\n", std::path::Path::new("/tmp"),
    ).remove(0);
    let query = QuerySession::new();
    let socket = query.path().unwrap();
    let mode = socket.parent().unwrap().metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    let engine = Engine::Remote(SshEngine {
        host, query, platform: None, endpoint: EngineTarget::endpoint("unix:///var/run/docker.sock").unwrap(),
    });
    let uses_socket = |command: Command| command.get_args().any(|arg| arg == socket.as_os_str());
    assert!(uses_socket(engine.stream_command(DockerCommand::new(engine.target(), "stats"))));
    assert!(!uses_socket(engine.command(DockerCommand::new(engine.target(), "start"))));
}

#[test]
fn builds_have_a_private_keepalive_budget_without_changing_probes() {
    let host = crate::remote::parse_ssh_config_str(
        "Host fixture\n HostName fixture.invalid\n User deploy\n", std::path::Path::new("/tmp"),
    ).remove(0);
    let engine = SshEngine {
        host, query: QuerySession::default(), platform: None,
        endpoint: EngineTarget::endpoint("unix:///var/run/docker.sock").unwrap(),
    };
    let build = remote_build_command(&engine, "build");
    let probe = ssh_query_command(&engine.host, "probe", None);
    for (command, limit) in [(&build, "ServerAliveCountMax=8"), (&probe, "ServerAliveCountMax=2")] {
        let args: Vec<_> = command.get_args().filter_map(|a| a.to_str()).collect();
        assert!(args.contains(&"ServerAliveInterval=15"));
        for guard in ["ClearAllForwardings=yes", "ForwardAgent=no", "ForwardX11=no", "PermitLocalCommand=no"] {
            assert!(args.contains(&guard));
        }
        assert_eq!(args.iter().filter(|a| a.starts_with("ServerAliveCountMax=")).count(), 1);
        assert!(args.contains(&limit));
    }
    assert!(build.get_args().collect::<Vec<_>>().windows(2).any(|pair| pair == ["-S", "none"]));
}
