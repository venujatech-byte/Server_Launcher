//! Select the local or SSH transport for a pinned Docker engine.

use crate::docker::{discovery::{probe_budget, run_probe_with_budget}, *};
use std::{
    io::{self, BufReader}, process::{Child, ChildStdout, Command, Stdio},
    sync::{atomic::{AtomicBool, Ordering}, mpsc::{self, Receiver, SyncSender}},
    thread::JoinHandle,
};
#[cfg(unix)]
use std::time::Duration;

// Capture only fields consumed by details and preflight. Full inspection includes
// environment values, command lines, arbitrary labels and health check logs.
const IMAGE_INSPECT: &str = concat!(
    r#"{"Id":{{json .Id}},"RepoTags":{{json .RepoTags}},"Created":{{json .Created}},"#,
    r#""Os":{{json .Os}},"Architecture":{{json .Architecture}},"Size":{{json .Size}},"#,
    r#""RootFS":{"Layers":{{json .RootFS.Layers}}}}"#,
);
const CONTAINER_INSPECT: &str = concat!(
    r#"{"Id":{{json .Id}},"Name":{{json .Name}},"Created":{{json .Created}},"#,
    r#""State":{"Status":{{json .State.Status}},"Running":{{json .State.Running}},"#,
    r#""Health":{{with index .State "Health"}}{"Status":{{json .Status}}}{{else}}null{{end}}},"#,
    r#""Config":{"Image":{{json .Config.Image}},"#,
    r#""Labels":{"com.docker.compose.project":{{with .Config.Labels}}{{json (index . "com.docker.compose.project")}}{{else}}null{{end}}},"#,
    r#""Healthcheck":{{with index .Config "Healthcheck"}}{"Test":["#,
    r#"{{if and .Test (eq (index .Test 0) "NONE")}}"NONE"{{end}}]}{{else}}null{{end}}},"#,
    r#""HostConfig":{"RestartPolicy":{{json .HostConfig.RestartPolicy}}},"#,
    r#""NetworkSettings":{"Ports":{{json .NetworkSettings.Ports}},"Networks":{{json .NetworkSettings.Networks}}},"#,
    r#""Mounts":{{json .Mounts}}}"#,
);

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

    pub(in crate::docker) fn inspect_batches<'a>(
        &'a self, resource: &'a str, ids: &'a [String], limit: usize,
        format: &'a str, cancel: Option<&'a AtomicBool>,
    ) -> impl Iterator<Item = Result<(&'a [String], String), String>> + 'a {
        bounded_batches(ids, limit, move |batch| {
            let mut args = vec!["inspect", "--format", format, "--"];
            args.extend(batch.iter().map(String::as_str));
            self.read_bytes(resource, &args, cancel)
        })
    }

    pub(in crate::docker) fn inspect_with_cancel(
        &self, resource: &str, selector: &str, cancel: Option<&AtomicBool>,
    ) -> Result<serde_json::Value, String> {
        let (format, expected) = match resource {
            "container" => (CONTAINER_INSPECT, Some(selector)),
            "image" => (IMAGE_INSPECT, selector.strip_prefix("sha256:")
                .is_some_and(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())).then_some(selector)),
            _ => return Err("Unsupported Docker inspection resource.".into()),
        };
        let args = ["inspect", "--format", format, "--", selector];
        let output = self.read_with_cancel(resource, &args, cancel)?;
        parsers::single_inspect(&output, expected)
    }

    pub(in crate::docker) fn read_with_cancel(
        &self, operation: &str, args: &[&str], cancel: Option<&AtomicBool>,
    ) -> Result<String, String> {
        self.read_bytes(operation, args, cancel).map_err(read_failure).and_then(decode_read)
    }

    pub(in crate::docker) fn read_bytes(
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

    /// Read-only streams may share the profile socket. Keep mutations on their own connection.
    pub(in crate::docker) fn stream_command(&self, docker: DockerCommand) -> Command {
        match self {
            Self::Local(_) => self.command(docker),
            Self::Remote(ssh) => remote_query_command(ssh, &remote_docker_command(&docker)),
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

// Keep the reduced batch size for the remaining IDs. Never expose partial JSON.
pub(in crate::docker) fn bounded_batches<'a>(
    mut ids: &'a [String], mut limit: usize,
    mut read: impl FnMut(&[String]) -> Result<Vec<u8>, SshDockerFailure> + 'a,
) -> impl Iterator<Item = Result<(&'a [String], String), String>> + 'a {
    std::iter::from_fn(move || {
        while !ids.is_empty() {
            let (batch, rest) = ids.split_at(limit.max(1).min(ids.len()));
            let result = read(batch);
            if matches!(result, Err(SshDockerFailure::Docker(ProbeFailure::OutputLimit))) && batch.len() > 1 {
                limit = batch.len() / 2;
                continue;
            }
            let output = result.map_err(read_failure).and_then(decode_read);
            ids = if output.is_ok() { rest } else { &[] };
            return Some(output.map(|text| (batch, text)));
        }
        None
    })
}

pub(in crate::docker) fn decode_read(bytes: Vec<u8>) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|_| "Docker returned output that is not valid UTF-8.".into())
}

pub(in crate::docker) fn with_stream<T: Send + 'static, R>(
    mut command: Command, name: &str, capacity: usize,
    next: fn(&mut BufReader<ChildStdout>) -> io::Result<Option<T>>,
    consume: impl FnOnce(&Receiver<T>) -> R,
) -> io::Result<R> {
    command.stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn()?;
    let (receive, reader) = start_reader(&mut child, capacity, |stdout, send| {
        std::thread::Builder::new().name(name.into()).spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some(item)) = next(&mut reader) {
                if send.send(item).is_err() {
                    break;
                }
            }
        })
    })?;
    let result = consume(&receive);
    // Release a blocked sender before stopping the process and joining the reader.
    drop(receive);
    stop_stream(&mut child);
    let _ = reader.join();
    Ok(result)
}

/// A stream without a reader cannot drain its pipe or report completion.
pub(in crate::docker) fn start_reader<T>(
    child: &mut Child, capacity: usize,
    spawn: impl FnOnce(ChildStdout, SyncSender<T>) -> io::Result<JoinHandle<()>>,
) -> io::Result<(Receiver<T>, JoinHandle<()>)> {
    let (send, receive) = mpsc::sync_channel(capacity);
    let reader = child.stdout.take()
        .ok_or_else(|| io::Error::other("Docker stream stdout pipe is missing"))
        .and_then(|stdout| spawn(stdout, send))
        .inspect_err(|_| stop_stream(child))?;
    Ok((receive, reader))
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

#[test]
fn oversized_inspects_shrink_without_repeating_verified_ids() {
    let ids = ["a", "b", "c", "d", "e"].map(String::from);
    let mut sizes = Vec::new();
    let rows = bounded_batches(&ids, 4, |batch| {
        sizes.push(batch.len());
        if batch.len() > 2 {
            return Err(SshDockerFailure::Docker(ProbeFailure::OutputLimit));
        }
        Ok(batch.concat().into_bytes())
    }).map(|read| {
        let (batch, text) = read.unwrap();
        assert_eq!(batch.concat(), text);
        text
    }).collect::<String>();
    assert_eq!(rows, "abcde");
    assert_eq!(sizes, [4, 2, 2, 1]);
}

#[test]
fn inspect_limit_on_one_id_and_unrelated_errors_are_terminal() {
    let ids = ["a", "b"].map(String::from);
    let mut reads = bounded_batches(&ids, 2, |_| Err(SshDockerFailure::Docker(ProbeFailure::OutputLimit)));
    assert_eq!(reads.next().unwrap().unwrap_err(), discovery::OUTPUT_LIMIT_MESSAGE);
    assert!(reads.next().is_none());
    let mut reads = bounded_batches(&ids, 2, |batch| {
        assert_eq!(batch.len(), 2);
        Err(SshDockerFailure::ReadTimeout)
    });
    assert!(reads.next().unwrap().is_err());
    assert!(reads.next().is_none());
}

#[test]
fn detail_inspection_excludes_raw_configuration_and_health_commands() {
    for format in [CONTAINER_INSPECT, IMAGE_INSPECT] {
        for field in ["{{json .}}", "{{json .Config}}", ".Env", ".Cmd", ".Args", ".Log", "{{json .Test}}", "{{json (index .Test"] {
            assert!(!format.contains(field));
        }
    }
    assert!(CONTAINER_INSPECT.contains("com.docker.compose.project"));
    assert!(IMAGE_INSPECT.contains("{{json .RepoTags}}"));
}

#[test]
fn canceled_image_verification_stops_before_launch() {
    let engine = Engine::Local(EngineTarget::new("fixture").unwrap());
    let canceled = AtomicBool::new(true);
    let result = engine.inspect_with_cancel("image", "fixture:latest", Some(&canceled));
    assert_eq!(result.unwrap_err(), "Docker read canceled.");
}
