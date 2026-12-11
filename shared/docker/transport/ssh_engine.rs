//! Resolve a saved SSH profile to a pinned Unix socket and reuse read connections.

use crate::docker::{command::CLEARED_DOCKER_ENV, discovery::output_text, *};
use crate::config::SshRemoteHost;
use std::{process::{Command, Output}, sync::atomic::{AtomicBool, Ordering}, time::{Duration, Instant, SystemTime}};

use crate::docker::transport::capture::{SshReadDeadline, PROBE_STARTED, SSH_START_BUDGET};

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
            socket: tempfile::Builder::new().prefix("sl-docker-").tempdir_in("/tmp")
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
        Ok((Self { host, endpoint, query }, status))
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
            "-o", "ControlMaster=auto", "-o", "ControlPersist=120s",
            "-o", "ClearAllForwardings=yes", "-o", "ForwardAgent=no",
            "-o", "ForwardX11=no", "-S",
        ]).arg(socket);
    }
    command.args(["-T", "--"]).arg(destination(host)).arg(request);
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

fn probe_script(script: &str) -> String {
    format!("printf '%s\\n' {} >&2\n{script}", quote_posix(PROBE_STARTED.trim_end()))
}

fn bounded_probe(
    host: &SshRemoteHost,
    budget: Duration,
    cancel: Option<&AtomicBool>,
    retry_timeout: bool,
    command: impl Fn(bool) -> Command,
) -> Result<(Output, bool), SshDockerFailure> {
    let first_deadline = Instant::now() + SSH_START_BUDGET + budget;
    let first = capture_probe(command(false), host, budget, first_deadline, cancel);
    let canceled = || cancel.is_some_and(|flag| flag.load(Ordering::Acquire));
    if let Some(deadline) = retry_deadline(&first, first_deadline, retry_timeout).filter(|_| !canceled()) {
        let jitter = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().subsec_millis();
        let delay = Duration::from_millis(u64::from(35 + jitter % 65));
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining > delay + Duration::from_secs(1) {
            std::thread::sleep(delay);
            if !canceled() && Instant::now() < deadline {
                return keep_started_timeout(first, capture_probe(command(true), host, budget, deadline, cancel));
            }
        }
    }
    first
}

fn keep_started_timeout<T>(
    first: Result<T, SshDockerFailure>, retry: Result<T, SshDockerFailure>,
) -> Result<T, SshDockerFailure> {
    if matches!(first, Err(SshDockerFailure::ReadTimeout))
        && matches!(retry, Err(SshDockerFailure::StartupTimeout))
    {
        first
    } else {
        retry
    }
}

fn retry_deadline(
    first: &Result<(Output, bool), SshDockerFailure>, first_deadline: Instant, retry_timeout: bool,
) -> Option<Instant> {
    match first {
        // Reserve time for a fresh connection without restarting the clock after a timeout.
        Err(SshDockerFailure::ReadTimeout) if retry_timeout => Some(first_deadline + Duration::from_secs(12)),
        Ok((output, _)) if retryable_disconnect(output) => Some(first_deadline),
        _ => None,
    }
}

fn retryable_disconnect(output: &Output) -> bool {
    output.status.code() == Some(255) && {
        let reason = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
        reason.contains("connection reset by peer") || reason.contains("broken pipe")
    }
}

fn capture_probe(command: Command, host: &SshRemoteHost, budget: Duration, hard_deadline: Instant, cancel: Option<&AtomicBool>) -> Result<(Output, bool), SshDockerFailure> {
    let uses_sshpass = command.get_program() == "sshpass" || command.get_args().nth(1).is_some_and(|arg| arg == "sshpass");
    let mut partial = (Vec::new(), Vec::new());
    let mut phase = SshReadDeadline::new(Instant::now(), budget, hard_deadline);
    let mut output = crate::docker::transport::capture::ssh_output(host, command, &mut phase, cancel, &mut partial)
        .map_err(|error| remote_capture_failure(error, phase.started || has_start_marker(&partial.1)))?;
    if let Some(marker) = output.stderr.windows(PROBE_STARTED.len()).position(|part| part == PROBE_STARTED.as_bytes()) {
        output.stderr.drain(marker..marker + PROBE_STARTED.len());
    }
    Ok((output, uses_sshpass))
}

fn has_start_marker(stderr: &[u8]) -> bool {
    stderr.windows(PROBE_STARTED.len()).any(|part| part == PROBE_STARTED.as_bytes())
}

pub(in crate::docker) fn remote_capture_failure(error: std::io::Error, started: bool) -> SshDockerFailure {
    match (error.kind(), started) {
        (std::io::ErrorKind::FileTooLarge, _) => SshDockerFailure::Docker(ProbeFailure::OutputLimit),
        (std::io::ErrorKind::TimedOut, true) => SshDockerFailure::ReadTimeout,
        (std::io::ErrorKind::TimedOut, false) => SshDockerFailure::StartupTimeout,
        _ => SshDockerFailure::Transport(error.to_string()),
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

#[cfg(test)]
#[test]
fn only_status_read_timeouts_extend_the_original_retry_budget() {
    let deadline = Instant::now() + Duration::from_secs(20);
    let timeout = Err(SshDockerFailure::ReadTimeout);
    assert_eq!(retry_deadline(&timeout, deadline, true), Some(deadline + Duration::from_secs(12)));
    assert_eq!(retry_deadline(&timeout, deadline, false), None);
    let unreachable = Err(SshDockerFailure::Transport("fixture".into()));
    assert_eq!(retry_deadline(&unreachable, deadline, true), None);
}

#[cfg(test)]
#[test]
fn a_retry_that_never_starts_keeps_the_confirmed_docker_timeout() {
    let timeout = || Err(SshDockerFailure::ReadTimeout);
    assert_eq!(
        keep_started_timeout::<()>(timeout(), Err(SshDockerFailure::StartupTimeout)),
        timeout()
    );
    assert_eq!(keep_started_timeout(timeout(), Ok(())), Ok(()));
    let transport = Err(SshDockerFailure::Transport("fixture host key error".into()));
    assert!(matches!(
        keep_started_timeout::<()>(timeout(), transport),
        Err(SshDockerFailure::Transport(message)) if message == "fixture host key error"
    ));
}
