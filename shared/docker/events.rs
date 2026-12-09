use super::{DockerCommand, Engine};
use std::{
    io::{self, BufRead, BufReader, Read},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

#[derive(Clone, Copy, Default)]
pub struct EventState {
    pub live: bool,
    pub revision: u64,
    pub connections: u64,
}

pub struct Events {
    state: Arc<Mutex<EventState>>,
    canceled: Arc<AtomicBool>,
}

#[derive(Debug, PartialEq)]
enum Event {
    Timed(u64),
    Oversized,
}

impl Drop for Events {
    fn drop(&mut self) {
        self.canceled.store(true, Ordering::Release);
    }
}

impl Events {
    pub fn start(engine: Engine, ctx: egui::Context) -> Self {
        let state = Arc::new(Mutex::new(EventState::default()));
        let canceled = Arc::new(AtomicBool::new(false));
        let worker_state = Arc::clone(&state);
        let worker_cancel = Arc::clone(&canceled);
        let _ = std::thread::Builder::new()
            .name("docker-events".into())
            .spawn(move || {
                let mut cursor = None;
                while !worker_cancel.load(Ordering::Acquire) {
                    let docker = event_command(&engine, cursor);
                    let mut command = match &engine {
                        Engine::Local(_) => engine.command(docker),
                        Engine::Remote(ssh) => {
                            super::remote_query_command(ssh, &super::remote_docker_command(&docker))
                        }
                    };
                    command
                        .stdin(Stdio::null())
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null());
                    #[cfg(unix)]
                    std::os::unix::process::CommandExt::process_group(&mut command, 0);

                    if let Ok(mut child) = command.spawn() {
                        let stdout = child.stdout.take().expect("stdout is piped");
                        let (send, receive) = std::sync::mpsc::sync_channel(32);
                        let reader = std::thread::spawn(move || {
                            let mut reader = BufReader::new(stdout);
                            while let Ok(Some(event)) = next_event(&mut reader) {
                                if send.send(event).is_err() {
                                    break;
                                }
                            }
                        });
                        let mut live = false;
                        while !worker_cancel.load(Ordering::Acquire) {
                            let changed = match receive.recv_timeout(Duration::from_millis(250)) {
                                Ok(event) => {
                                    for event in
                                        std::iter::once(event).chain(receive.try_iter().take(32))
                                    {
                                        if let Event::Timed(time) = event {
                                            cursor = Some(time.max(cursor.unwrap_or_default()));
                                        }
                                    }
                                    true
                                }
                                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => false,
                                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                            };
                            if changed || !live {
                                let mut state = worker_state.lock().unwrap();
                                if !live {
                                    state.connections += 1;
                                }
                                live = true;
                                state.live = true;
                                state.revision += 1;
                                ctx.request_repaint();
                            }
                        }
                        drop(receive);
                        super::stop_stream(&mut child);
                        let _ = reader.join();
                    }
                    worker_state.lock().unwrap().live = false;
                    ctx.request_repaint();
                    for _ in 0..8 {
                        if worker_cancel.load(Ordering::Acquire) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(250));
                    }
                }
            });
        Self { state, canceled }
    }

    pub fn state(&self) -> EventState {
        *self.state.lock().unwrap()
    }
}

fn event_command(engine: &Engine, cursor: Option<u64>) -> DockerCommand {
    let mut command =
        DockerCommand::new(engine.target(), "events").args(["--format", "{{json .}}"]);
    for filter in [
        "type=container",
        "type=image",
        "type=volume",
        "type=network",
    ] {
        command = command.args(["--filter", filter]);
    }
    if let Some(time) = cursor {
        command = command.arg("--since").arg(format!(
            "{}.{:09}",
            time / 1_000_000_000,
            time % 1_000_000_000
        ));
    }
    command
}

fn next_event(reader: &mut impl BufRead) -> io::Result<Option<Event>> {
    let mut line = Vec::new();
    loop {
        line.clear();
        if (&mut *reader)
            .take(64 * 1024)
            .read_until(b'\n', &mut line)?
            == 0
        {
            return Ok(None);
        }
        if line.last() != Some(&b'\n') {
            // Resume can replay this record. Drain it without growing the parse buffer.
            reader.skip_until(b'\n')?;
            return Ok(Some(Event::Oversized));
        } else if let Some(time) = event_time(&line) {
            return Ok(Some(Event::Timed(time)));
        }
    }
}

fn event_time(line: &[u8]) -> Option<u64> {
    let event: serde_json::Value = serde_json::from_slice(line).ok()?;
    event["timeNano"].as_u64().filter(|time| *time > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_resume_preserves_subsecond_precision() {
        let engine = Engine::Local(super::super::EngineTarget::new("default").unwrap());
        let cursor = event_time(br#"{"timeNano":1234567890}"#);
        let command = event_command(&engine, cursor);
        assert!(command
            .argv()
            .ends_with(&["--since".into(), "1.234567890".into()]));
        assert_eq!(event_time(b"invalid"), None);
    }

    #[test]
    fn oversized_events_do_not_prevent_later_events_from_refreshing_inventory() {
        let input = format!(
            "{{\"timeNano\":123,\"label\":\"{}\"}}\ninvalid\n{{\"timeNano\":456}}\n",
            "x".repeat(80 * 1024)
        );
        let mut input = input.as_bytes();
        assert_eq!(next_event(&mut input).unwrap(), Some(Event::Oversized));
        assert_eq!(next_event(&mut input).unwrap(), Some(Event::Timed(456)));
        assert_eq!(next_event(&mut input).unwrap(), None);
    }
}
