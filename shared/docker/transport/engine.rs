//! Select the local or SSH transport for a pinned Docker engine.

use crate::docker::{discovery::{probe_budget, run_probe_with_budget}, *};
use std::{process::Command, sync::atomic::{AtomicBool, Ordering}};
#[cfg(unix)]
use std::time::Duration;

#[derive(Clone)]
pub(in crate::docker) enum Engine {
    Local(EngineTarget),
    Remote(SshEngine),
}

impl Engine {
    pub(in crate::docker) fn target(&self) -> &EngineTarget {
        match self {
            Self::Local(target) => target,
            Self::Remote(engine) => &engine.endpoint,
        }
    }

    pub(in crate::docker) fn read(&self, operation: &str, args: &[&str]) -> Result<String, String> {
        self.read_with_cancel(operation, args, None)
    }

    pub(in crate::docker) fn inspect_containers(
        &self, ids: &[String], format: &str, cancel: Option<&AtomicBool>,
    ) -> Result<String, String> {
        let mut args = vec!["inspect", "--format", format, "--"];
        args.extend(ids.iter().map(String::as_str));
        self.read_with_cancel("container", &args, cancel)
    }

    pub(in crate::docker) fn inspect(&self, resource: &str, selector: &str) -> Result<serde_json::Value, String> {
        self.inspect_with_cancel(resource, selector, None)
    }

    pub(in crate::docker) fn inspect_with_cancel(
        &self, resource: &str, selector: &str, cancel: Option<&AtomicBool>,
    ) -> Result<serde_json::Value, String> {
        let args = ["inspect", "--format", "{{json .}}", "--", selector];
        let output = self.read_with_cancel(resource, &args, cancel)?;
        parsers::single_inspect(&output)
    }

    pub(in crate::docker) fn read_with_cancel(
        &self, operation: &str, args: &[&str], cancel: Option<&AtomicBool>,
    ) -> Result<String, String> {
        self.read_bytes(operation, args, cancel).map_err(read_failure).and_then(decode_read)
    }

    fn read_bytes(
        &self, operation: &str, args: &[&str], cancel: Option<&AtomicBool>,
    ) -> Result<Vec<u8>, SshDockerFailure> {
        if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
            return Err(SshDockerFailure::Docker(ProbeFailure::CommandFailed("Docker read canceled.".into())));
        }
        match self {
            Self::Local(target) => run_probe_with_budget(
                DockerCommand::new(target, operation)
                    .args(args.iter().copied())
                    .to_command(),
                probe_budget(operation, args),
                cancel,
            )
            .map_err(SshDockerFailure::Docker),
            Self::Remote(engine) => engine.probe_with_cancel(operation, args, cancel),
        }
    }

    pub(in crate::docker) fn command(&self, docker: DockerCommand) -> Command {
        match self {
            Self::Local(_) => {
                let command = docker.to_command();
                #[cfg(windows)]
                let command = {
                    let mut command = command;
                    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
                    command
                };
                command
            }
            Self::Remote(engine) => remote_binary_command(engine, &remote_docker_command(&docker)),
        }
    }
}

fn decode_read(bytes: Vec<u8>) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|_| "Docker returned output that is not valid UTF-8.".into())
}

pub(in crate::docker) fn stop_stream(child: &mut std::process::Child) {
    #[cfg(unix)]
    unsafe {
        // Let sudo relay termination to the elevated Docker process before killing the group.
        let group = -(child.id() as i32);
        if libc::kill(group, libc::SIGTERM) == 0 {
            std::thread::sleep(Duration::from_millis(100));
        }
        // The unreaped child still owns this process group, including any sshpass child.
        libc::kill(group, libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub(in crate::docker) fn read_failure(failure: SshDockerFailure) -> String {
    match failure {
        SshDockerFailure::Transport(reason) => format!("SSH unavailable: {reason}"),
        SshDockerFailure::StartupTimeout => ssh_engine::SSH_START_TIMEOUT_MESSAGE.into(),
        SshDockerFailure::ReadTimeout => ssh_engine::READ_TIMEOUT_MESSAGE.into(),
        SshDockerFailure::Docker(ProbeFailure::PermissionDenied(_)) => {
            "Permission denied accessing the Docker socket.".into()
        }
        SshDockerFailure::Docker(ProbeFailure::OutputLimit) => discovery::OUTPUT_LIMIT_MESSAGE.into(),
        SshDockerFailure::Docker(ProbeFailure::CliMissing) => "Docker CLI missing.".into(),
        SshDockerFailure::Docker(
            ProbeFailure::DaemonUnavailable(reason) | ProbeFailure::CommandFailed(reason),
        ) => reason,
    }
}

#[cfg(test)]
#[test]
fn docker_reads_preserve_unicode_and_reject_invalid_utf8() {
    let row = r#"{"Name":"café"}"#;
    assert_eq!(decode_read(row.as_bytes().to_vec()).unwrap(), row);
    assert!(decode_read(b"{\"Name\":\"caf\xff\"}".to_vec()).is_err());
}
