use super::{DockerCommand, Engine};
use std::{
    io::{BufRead, BufReader, Read},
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
}

pub struct Events {
    state: Arc<Mutex<EventState>>,
    canceled: Arc<AtomicBool>,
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
                    let mut command = engine.command(event_command(&engine, cursor));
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
                            loop {
                                let mut line = Vec::new();
                                match (&mut reader).take(64 * 1024).read_until(b'\n', &mut line) {
                                    Ok(0) | Err(_) => break,
                                    Ok(_) if line.last() != Some(&b'\n') => break,
                                    Ok(_) => {
                                        if let Some(time) = event_time(&line) {
                                            if send.send(time).is_err() {
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        });
                        let mut live = false;
                        while !worker_cancel.load(Ordering::Acquire) {
                            let changed = match receive.recv_timeout(Duration::from_millis(250)) {
                                Ok(time) => {
                                    cursor = Some(time.max(cursor.unwrap_or_default()));
                                    for time in receive.try_iter().take(32) {
                                        cursor = Some(time.max(cursor.unwrap_or_default()));
                                    }
                                    true
                                }
                                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => false,
                                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                            };
                            if changed || !live {
                                live = true;
                                let mut state = worker_state.lock().unwrap();
                                state.live = true;
                                state.revision += 1;
                                ctx.request_repaint();
                            }
                        }
                        drop(receive);
                        #[cfg(unix)]
                        unsafe {
                            // The unreaped child still owns its process group.
                            libc::kill(-(child.id() as i32), libc::SIGKILL);
                        }
                        let _ = child.kill();
                        let _ = child.wait();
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
}
