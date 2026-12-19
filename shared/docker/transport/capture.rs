//! Apply Docker capture limits, private diagnostics and platform console policy.

use crate::{
    config::SshRemoteHost,
    launcher_logs::{Run, Source},
    remote::docker_capture,
};
use std::{
    io::{self, Read},
    process::{Command, Output},
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

pub(in crate::docker) const PROBE_STARTED: &str = "__SL_DOCKER_PROBE_STARTED__\n";
pub(in crate::docker) const SSH_START_BUDGET: Duration = Duration::from_secs(8);

pub(crate) struct SshReadDeadline {
    pub(crate) deadline: Instant,
    pub(crate) started: bool,
    read_budget: Duration,
    hard_deadline: Instant,
    prefix: Vec<u8>,
}

impl SshReadDeadline {
    pub(in crate::docker) fn new(now: Instant, read_budget: Duration, hard_deadline: Instant) -> Self {
        Self {
            deadline: (now + SSH_START_BUDGET).min(hard_deadline),
            started: false,
            read_budget,
            hard_deadline,
            prefix: Vec::new(),
        }
    }

    pub(crate) fn observe(&mut self, stderr: &mut impl Read, now: Instant) {
        if self.started {
            return;
        }
        let mut block = [0; 4096];
        let Ok(n) = stderr.read(&mut block) else { return };
        if n == 0 {
            return;
        }
        self.prefix.extend_from_slice(&block[..n]);
        let marker = PROBE_STARTED.as_bytes();
        if self.prefix.windows(marker.len()).any(|bytes| bytes == marker) {
            self.started = true;
            self.deadline = (now + self.read_budget).min(self.hard_deadline);
        } else {
            // A read can end partway through the marker while SSH is appending.
            let drop = self.prefix.len().saturating_sub(marker.len() - 1);
            self.prefix.drain(..drop);
        }
    }
}

pub(in crate::docker) fn project_output(
    host: &SshRemoteHost, script: &str, cancel: &AtomicBool, limit: u64,
) -> io::Result<Output> {
    let command = super::ssh_engine::build_docker_binary_ssh_command(host, script);
    let run = Run::remote(&command, Source::System, &host.id, Some(&host.name));
    crate::ssh_credentials::redact_host_secret(&run, &host);
    docker_capture(command, Duration::from_secs(15), Some(cancel), None, None, limit, Some(run), None)
}

pub(in crate::docker) fn ssh_output(
    host: &SshRemoteHost,
    command: Command,
    phase: &mut SshReadDeadline,
    cancel: Option<&AtomicBool>,
    partial: &mut (Vec<u8>, Vec<u8>),
) -> io::Result<Output> {
    let run = Run::remote(&command, Source::System, &host.id, Some(&host.name));
    crate::ssh_credentials::redact_host_secret(&run, &host);
    docker_capture(
        command,
        SSH_START_BUDGET,
        cancel,
        None,
        Some(partial),
        4 * 1024 * 1024,
        Some(run),
        Some(phase),
    )
}

pub(in crate::docker) fn output(
    command: Command,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
    input: Option<&[u8]>,
) -> io::Result<Output> {
    #[cfg(windows)]
    let command = {
        let mut command = command;
        crate::commands::hide_console(&mut command);
        command
    };
    docker_capture(command, timeout, cancel, input, None, 1024 * 1024, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn capture_stops_a_writer_before_its_deadline() {
        let mut command = Command::new("sh");
        command.args(["-c", "printf oversized; exec sleep 30"]);
        let result = docker_capture(command, Duration::from_secs(3), None, None, None, 4, None, None);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::FileTooLarge);
    }

    #[test]
    fn docker_budget_starts_on_the_marker_and_cannot_extend_the_total_budget() {
        let now = Instant::now();
        let hard = now + Duration::from_secs(20);
        let mut phase = SshReadDeadline::new(now, Duration::from_secs(12), hard);
        assert_eq!(phase.deadline, now + SSH_START_BUDGET);
        let (first, last) = PROBE_STARTED.as_bytes().split_at(7);
        phase.observe(&mut &first[..], now + Duration::from_secs(4));
        assert!(!phase.started);
        phase.observe(&mut &last[..], now + Duration::from_secs(7));
        assert!(phase.started);
        assert_eq!(phase.deadline, now + Duration::from_secs(19));

        let mut retry = SshReadDeadline::new(now + Duration::from_secs(10), Duration::from_secs(12), hard);
        retry.observe(&mut PROBE_STARTED.as_bytes(), now + Duration::from_secs(12));
        assert_eq!(retry.deadline, hard);
    }
}
