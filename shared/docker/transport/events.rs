//! Manage Docker event subscriptions and inventory revisions.

mod record;
use record::{next_event, Event, Resource};

use crate::docker::{DockerCommand, Engine};
use std::{
    io::{self, BufReader},
    process::{Child, ChildStdout, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    thread::{Builder, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Default)]
pub struct EventState {
    pub reachable: bool,
    pub live: bool,
    pub connections: u64,
    revisions: [u64; 5],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::docker) enum Inventory {
    Containers,
    Images,
    Compose,
    Volumes,
    Networks,
}

impl EventState {
    pub(in crate::docker) fn revision(self, inventory: Inventory) -> u64 {
        self.revisions[inventory as usize]
    }

    fn invalidate_all(&mut self) {
        for revision in &mut self.revisions {
            *revision += 1;
        }
    }

    fn mark_reachable(&mut self) {
        if !self.reachable {
            self.reachable = true;
            self.connections += 1;
            self.invalidate_all();
        }
    }

    fn mark_unreachable(&mut self) -> bool {
        let changed = self.reachable || self.live;
        self.reachable = false;
        self.live = false;
        changed
    }

    fn publish(&mut self, burst: impl IntoIterator<Item = Event>, cursor: &mut Option<u64>) -> bool {
        let mut changed = !self.live;
        self.mark_reachable();
        self.live = true;
        for event in burst {
            match event {
                Event::Timed(time, resource) => {
                    *cursor = Some(time.max(cursor.unwrap_or_default()));
                    changed |= self.apply(resource);
                }
                Event::Gap => {
                    *cursor = None;
                    self.invalidate_all();
                    changed = true;
                }
            }
        }
        changed
    }

    fn apply(&mut self, resource: Resource) -> bool {
        use Inventory::*;
        let inventories: &[_] = match resource {
            Resource::Container => &[Containers],
            Resource::ContainerMembership => &[Containers, Images, Compose, Volumes, Networks],
            Resource::ContainerState => &[Containers, Compose, Volumes, Networks],
            Resource::Image => &[Images],
            Resource::Volume => &[Volumes],
            Resource::Network => &[Networks],
            Resource::NetworkAttachment => &[Containers, Networks],
            Resource::VolumeAttachment => &[Containers, Volumes],
            Resource::Ignored => return false,
            Resource::Unknown => {
                self.invalidate_all();
                return true;
            }
        };
        for &inventory in inventories {
            self.revisions[inventory as usize] += 1;
        }
        true
    }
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
    pub fn start(engine: Engine, wake: impl Fn() + Send + 'static) -> Self {
        // The page starts this worker only after Docker discovery verifies engine access.
        let state = Arc::new(Mutex::new(EventState { reachable: true, connections: 1, ..Default::default() }));
        let canceled = Arc::new(AtomicBool::new(false));
        let worker_state = Arc::clone(&state);
        let worker_cancel = Arc::clone(&canceled);
        let worker = Builder::new()
            .name("docker-events".into())
            .spawn(move || {
                let mut cursor = None;
                while !worker_cancel.load(Ordering::Acquire) {
                    let docker = event_command(&engine, cursor);
                    let mut command = match &engine {
                        Engine::Local(_) => engine.command(docker),
                        Engine::Remote(ssh) => {
                            crate::docker::remote_query_command(ssh, &crate::docker::remote_docker_command(&docker))
                        }
                    };
                    command
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null());
                    #[cfg(unix)]
                    std::os::unix::process::CommandExt::process_group(&mut command, 0);

                    if let Ok((mut child, receive, reader)) = command.spawn().and_then(|mut child| {
                        let (receive, reader) = start_reader(&mut child, spawn_reader)?;
                        Ok((child, receive, reader))
                    }) {
                        while !worker_cancel.load(Ordering::Acquire) {
                            match receive.recv_timeout(Duration::from_millis(250)) {
                                Ok(event) => {
                                    // Set a deadline from the first event so a busy stream cannot starve publication.
                                    let deadline = Instant::now() + Duration::from_millis(75);
                                    let burst = std::iter::once(event).chain((0..32).map_while(|_| {
                                        receive.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok()
                                    }));
                                    // Only this worker publishes. Never hold the UI lock while receiving.
                                    let mut next = *worker_state.lock().unwrap();
                                    if next.publish(burst, &mut cursor) {
                                        *worker_state.lock().unwrap() = next;
                                        wake();
                                    }
                                }
                                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                                    let reachable = worker_state.lock().unwrap().reachable;
                                    if !reachable {
                                        // An idle subscription emits no acknowledgment. A separate
                                        // Docker read verifies reachability without claiming events work.
                                        if !engine.read_with_cancel("version", &["--format", "{{with .Server}}{{json .Os}}{{end}}"], Some(&worker_cancel))
                                            .ok().and_then(|os| serde_json::from_str::<String>(&os).ok())
                                            .is_some_and(|os| os == "linux")
                                        {
                                            break;
                                        }
                                        worker_state.lock().unwrap().mark_reachable();
                                        wake();
                                    }
                                }
                                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                            }
                        }
                        drop(receive);
                        crate::docker::stop_stream(&mut child);
                        let _ = reader.join();
                    }
                    let changed = worker_state.lock().unwrap().mark_unreachable();
                    if changed {
                        wake();
                    }
                    for _ in 0..8 {
                        if worker_cancel.load(Ordering::Acquire) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(250));
                    }
                }
            });
        if worker.is_err() {
            state.lock().unwrap().mark_unreachable();
        }
        Self { state, canceled }
    }

    pub fn state(&self) -> EventState {
        *self.state.lock().unwrap()
    }
}

fn start_reader(
    child: &mut Child,
    spawn: impl FnOnce(ChildStdout, SyncSender<Event>) -> io::Result<JoinHandle<()>>,
) -> io::Result<(Receiver<Event>, JoinHandle<()>)> {
    let (send, receive) = mpsc::sync_channel(32);
    let reader = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("Docker events stdout pipe is missing"))
        .and_then(|stdout| spawn(stdout, send));
    match reader {
        Ok(reader) => Ok((receive, reader)),
        Err(error) => {
            crate::docker::stop_stream(child);
            Err(error)
        }
    }
}

fn spawn_reader(stdout: ChildStdout, send: SyncSender<Event>) -> io::Result<JoinHandle<()>> {
    Builder::new().name("docker-event-reader".into()).spawn(move || {
        let mut reader = BufReader::new(stdout);
        while let Ok(Some(event)) = next_event(&mut reader) {
            if send.send(event).is_err() {
                break;
            }
        }
    })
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
    // Cover the gap between discovery and subscription using the Docker host clock.
    let since = match cursor {
        Some(time) => format!("{}.{:09}", time / 1_000_000_000, time % 1_000_000_000),
        None => "30s".into(),
    };
    command.arg("--since").arg(since)
}

#[cfg(test)]
mod tests;
