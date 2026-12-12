//! Bound SSH startup and Docker execution, retry reads and classify failures.

use super::*;
use crate::docker::discovery::output_text;
use crate::docker::transport::capture::{SshReadDeadline, PROBE_STARTED, SSH_START_BUDGET};
use std::{process::Output, sync::atomic::Ordering, time::{Instant, SystemTime}};

pub(super) fn probe_script(script: &str) -> String {
    format!("printf '%s\\n' {} >&2\n{script}", quote_posix(PROBE_STARTED.trim_end()))
}

pub(super) fn bounded_probe(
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

pub(super) fn checked_output(output: Output, uses_sshpass: bool) -> Result<Vec<u8>, SshDockerFailure> {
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
