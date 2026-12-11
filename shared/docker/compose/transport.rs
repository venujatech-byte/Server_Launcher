//! Run pinned Compose commands with bounded output and no raw diagnostics.

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use zeroize::Zeroizing;

const COMPOSE_ENV: &[&str] = &[
    "COMPOSE_FILE",
    "COMPOSE_PROJECT_NAME",
    "COMPOSE_PROFILES",
    "COMPOSE_ENV_FILES",
    "COMPOSE_PATH_SEPARATOR",
    "COMPOSE_IGNORE_ORPHANS",
    "COMPOSE_REMOVE_ORPHANS",
];
const CONFIG_LIMIT: u64 = 1024 * 1024;

pub(in crate::docker) fn compose_command(engine: &Engine, docker: DockerCommand) -> Command {
    compose_transport(engine, docker, super::super::remote_binary_command)
}

pub(super) fn compose_query(engine: &Engine, docker: DockerCommand) -> Command {
    compose_transport(engine, docker, super::super::remote_query_command)
}

fn compose_transport(
    engine: &Engine,
    docker: DockerCommand,
    ssh_command: fn(&super::super::SshEngine, &str) -> Command,
) -> Command {
    match engine {
        Engine::Local(_) => {
            let mut command = engine.command(docker);
            for name in COMPOSE_ENV {
                command.env_remove(name);
            }
            command
        }
        Engine::Remote(ssh) => {
            let script = format!(
                "unset {}; {}",
                COMPOSE_ENV.join(" "),
                super::super::remote_docker_command(&docker)
            );
            ssh_command(ssh, &script)
        }
    }
}

// Compose errors can contain interpolated values, so discard stderr and hold bounded stdout in memory.
pub(in crate::docker) fn capture(command: Command, failure: &str) -> Result<Zeroizing<String>, String> {
    capture_with_cancel(command, failure, None)
}

pub(super) fn capture_with_cancel(
    mut command: Command, failure: &str, cancel: Option<&AtomicBool>,
) -> Result<Zeroizing<String>, String> {
    let canceled = || cancel.is_some_and(|flag| flag.load(Ordering::Acquire));
    if canceled() {
        return Err("Compose read canceled.".into());
    }
    command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().map_err(|_| failure.to_owned())?;
    let stdout = child.stdout.take().expect("stdout is piped");
    let (tx, rx) = mpsc::channel();
    if std::thread::Builder::new()
        .name("compose-output".into())
        .spawn(move || {
            let mut bytes = Zeroizing::new(Vec::new());
            let result = stdout
                .take(CONFIG_LIMIT + 1)
                .read_to_end(&mut bytes)
                .map(|_| bytes);
            let _ = tx.send(result);
        })
        .is_err()
    {
        super::super::stop_stream(&mut child);
        return Err(failure.into());
    }
    let start = Instant::now();
    let mut output = None;
    let status = loop {
        if canceled() {
            super::super::stop_stream(&mut child);
            return Err("Compose read canceled.".into());
        }
        if output.is_none() {
            match rx.try_recv() {
                Ok(Ok(bytes)) if bytes.len() as u64 <= CONFIG_LIMIT => output = Some(bytes),
                Err(TryRecvError::Empty) => {}
                _ => {
                    super::super::stop_stream(&mut child);
                    return Err(failure.into());
                }
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < Duration::from_secs(20) => {
                std::thread::sleep(Duration::from_millis(50))
            }
            _ => {
                super::super::stop_stream(&mut child);
                return Err(failure.into());
            }
        }
    };
    if !status.success() {
        return Err(failure.into());
    }
    let bytes = output
        .or_else(|| rx.recv_timeout(Duration::from_secs(1)).ok()?.ok())
        .filter(|bytes| bytes.len() as u64 <= CONFIG_LIMIT)
        .ok_or_else(|| failure.to_owned())?;
    decode_capture(bytes, failure)
}

fn decode_capture(mut bytes: Zeroizing<Vec<u8>>, failure: &str) -> Result<Zeroizing<String>, String> {
    String::from_utf8(std::mem::take(&mut *bytes))
        .map(Zeroizing::new)
        .map_err(|error| {
            let _private_bytes = Zeroizing::new(error.into_bytes());
            failure.to_owned()
        })
}

#[cfg(test)]
#[test]
fn compose_capture_reports_invalid_text_without_echoing_the_bytes() {
    let decoded = decode_capture(Zeroizing::new(b"fixture".to_vec()), "unreadable").unwrap();
    assert_eq!(decoded.as_str(), "fixture");
    assert_eq!(
        decode_capture(Zeroizing::new(b"fixture\xff".to_vec()), "unreadable").unwrap_err(),
        "unreadable"
    );
}
