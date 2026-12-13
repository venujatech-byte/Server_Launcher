//! Captures bounded container or Compose logs and cancels the backing process.

use crate::docker::{DockerCommand, Engine};
use std::{
    collections::VecDeque,
    io::{self, Read},
    process::Stdio,
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex},
    time::{Duration, Instant},
};

const LIMIT: usize = 128 * 1024;

pub(super) fn container_logs(engine: &Engine, id: &str, tail: &str, follow: bool) -> std::process::Command {
    let mut args = vec!["logs", "--tail", tail, "--timestamps"];
    if follow {
        args.push("--follow");
    }
    args.extend(["--", id]);
    engine.stream_command(DockerCommand::new(engine.target(), "container").args(args))
}

#[derive(Default)]
pub(super) struct Output {
    bytes: VecDeque<u8>,
    text: Option<Arc<str>>,
    pub(super) clipped: bool,
    pub(super) done: bool,
    pub(super) error: Option<String>,
}

impl Output {
    pub(super) fn append(&mut self, bytes: &[u8]) {
        let bytes = if bytes.len() > LIMIT {
            self.clipped = true;
            &bytes[bytes.len() - LIMIT..]
        } else {
            bytes
        };
        let excess = (self.bytes.len() + bytes.len()).saturating_sub(LIMIT);
        self.clipped |= excess > 0;
        self.bytes.drain(..excess);
        self.bytes.extend(bytes);
        self.text = None;
    }

    pub(super) fn text(&mut self) -> Arc<str> {
        Arc::clone(self.text.get_or_insert_with(|| {
            String::from_utf8_lossy(self.bytes.make_contiguous()).as_ref().into()
        }))
    }
}

pub(super) struct Session {
    pub(super) output: Arc<Mutex<Output>>,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) follow: bool,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Session {
    pub(super) fn start(
        wake: impl Fn() + Clone + Send + 'static,
        make_command: impl FnOnce(bool, &AtomicBool) -> Result<std::process::Command, String> + Send + 'static,
        follow: bool,
    ) -> Self {
        let output = Arc::new(Mutex::new(Output::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_output = Arc::clone(&output);
        let worker_cancel = Arc::clone(&cancel);
        let worker = std::thread::Builder::new()
            .name("docker-logs".into())
            .spawn(move || {
                let result = make_command(follow, &worker_cancel).and_then(|command| {
                    if worker_cancel.load(Ordering::Acquire) {
                        return Err("Log request canceled.".into());
                    }
                    collect(command, &worker_output, &worker_cancel, wake.clone(), follow)
                });
                let mut output = worker_output.lock().unwrap();
                output.done = true;
                if !worker_cancel.load(Ordering::Acquire) {
                    output.error = result.err();
                }
                wake();
            });
        if let Err(error) = worker {
            let mut output = output.lock().unwrap();
            output.done = true;
            output.error = Some(format!("Could not start log reader: {error}"));
        }
        Self {
            output,
            cancel,
            follow,
        }
    }
}

fn collect(
    mut command: std::process::Command,
    output: &Arc<Mutex<Output>>,
    cancel: &AtomicBool,
    wake: impl Fn() + Send + 'static,
    follow: bool,
) -> Result<(), String> {
    let open = |error: io::Error| format!("Could not read Docker logs: {error}");
    let (mut reader, writer) = io::pipe().map_err(open)?;
    command
        .stdout(Stdio::from(writer.try_clone().map_err(open)?))
        .stderr(Stdio::from(writer));
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().map_err(open)?;
    drop(command);
    let read_output = Arc::clone(output);
    let drain = std::thread::Builder::new()
        .name("docker-log-output".into())
        .spawn(move || -> io::Result<()> {
            let mut block = [0; 8192];
            loop {
                let len = reader.read(&mut block)?;
                if len == 0 {
                    return Ok(());
                }
                read_output.lock().unwrap().append(&block[..len]);
                wake();
            }
        })
        .inspect_err(|_| crate::docker::stop_stream(&mut child))
        .map_err(open)?;
    let mut closed = None;
    let started = Instant::now();
    let status = loop {
        if cancel.load(Ordering::Acquire)
            || (!follow && started.elapsed() >= Duration::from_secs(15))
        {
            crate::docker::stop_stream(&mut child);
            break Err("Reading recent logs timed out or was interrupted.".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {
                // EOF can precede normal process exit. Allow a short grace period for cleanup.
                if drain.is_finished() && closed.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(1) {
                    crate::docker::stop_stream(&mut child);
                    break Err("Docker closed the log stream without exiting.".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => {
                crate::docker::stop_stream(&mut child);
                break Err(open(error));
            }
        }
    };
    drain.join()
        .map_err(|_| "The log reader stopped unexpectedly.".to_owned())?
        .map_err(open)?;
    if status?.success() {
        return Ok(());
    }
    let text = output.lock().unwrap().text();
    let lower = text.to_ascii_lowercase();
    if lower.contains("logging driver")
        && (lower.contains("does not support reading") || lower.contains("doesn't support reading"))
    {
        return Err("The logging driver does not support reading logs through Docker.".into());
    }
    Err("Docker could not read the logs. See the output for details.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn follow_stops_when_the_child_closes_both_streams() {
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "exec >/dev/null 2>&1; exec sleep 5"]);
        let result = collect(command, &Arc::default(), &AtomicBool::new(false), || {}, true);
        assert_eq!(result.unwrap_err(), "Docker closed the log stream without exiting.");
    }

    #[test]
    fn log_buffer_keeps_only_the_latest_bytes() {
        let mut output = Output::default();
        output.append(&vec![b'x'; LIMIT + 1]);
        output.append(b"end");
        assert_eq!(output.bytes.len(), LIMIT);
        assert!(output.text().ends_with("end"));
        assert!(output.clipped);
    }

    #[test]
    fn log_text_is_shared_until_the_stream_changes() {
        let mut output = Output::default();
        output.append(b"one\n");
        let first = output.text();
        assert!(Arc::ptr_eq(&first, &output.text()));
        output.append(b"two\n");
        assert_eq!(first.as_ref(), "one\n");
        assert_eq!(output.text().as_ref(), "one\ntwo\n");
    }
}
