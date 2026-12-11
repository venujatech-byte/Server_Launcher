//! Implements Docker events.

use crate::docker::{DockerCommand, Engine};
use std::{
    io::{self, BufRead, BufReader, Read},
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

#[derive(Debug, PartialEq)]
enum Event {
    Timed(u64, Resource),
    Gap,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Resource {
    Container,
    ContainerMembership,
    ContainerState,
    Image,
    Volume,
    Network,
    NetworkAttachment,
    VolumeAttachment,
    Ignored,
    Unknown,
}

impl Drop for Events {
    fn drop(&mut self) {
        self.canceled.store(true, Ordering::Release);
    }
}

impl Events {
    pub fn start(engine: Engine, ctx: egui::Context) -> Self {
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
                        .stdin(Stdio::null())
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
                                    })).collect::<Vec<_>>();
                                    let mut state = worker_state.lock().unwrap();
                                    let mut changed = !state.reachable || !state.live;
                                    state.mark_reachable();
                                    if !state.live {
                                        // Refresh once after the subscription has delivered data.
                                        state.invalidate_all();
                                        state.live = true;
                                    }
                                    for event in burst {
                                        match event {
                                            Event::Timed(time, resource) => {
                                                cursor = Some(time.max(cursor.unwrap_or_default()));
                                                changed |= state.apply(resource);
                                            }
                                            Event::Gap => {
                                                cursor = None;
                                                state.invalidate_all();
                                                changed = true;
                                            }
                                        }
                                    }
                                    if changed {
                                        ctx.request_repaint();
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
                                        ctx.request_repaint();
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
                        ctx.request_repaint();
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
            // Drain the unread part without growing the parse buffer.
            reader.skip_until(b'\n')?;
            return Ok(Some(Event::Gap));
        }
        if !line.iter().all(u8::is_ascii_whitespace) {
            return Ok(Some(parse_event(&line).unwrap_or(Event::Gap)));
        }
    }
}

fn parse_event(line: &[u8]) -> Option<Event> {
    let event: serde_json::Value = serde_json::from_slice(line).ok()?;
    let time = event["timeNano"].as_u64().filter(|time| *time > 0)?;
    let resource = match (event["Type"].as_str(), event["Action"].as_str()) {
        (Some("container"), Some("create" | "destroy" | "rename")) => Resource::ContainerMembership,
        (Some("container"), Some("start" | "stop" | "die" | "pause" | "unpause" | "restart" | "kill" | "oom")) => Resource::ContainerState,
        (Some("container"), Some(action)) if action.starts_with("exec_") || matches!(action, "attach" | "detach" | "top") => Resource::Ignored,
        (Some("container"), _) => Resource::Container,
        (Some("image"), _) => Resource::Image,
        (Some("volume"), Some("mount" | "unmount")) => Resource::VolumeAttachment,
        (Some("volume"), _) => Resource::Volume,
        (Some("network"), Some("connect" | "disconnect")) => Resource::NetworkAttachment,
        (Some("network"), _) => Resource::Network,
        _ => Resource::Unknown,
    };
    Some(Event::Timed(time, resource))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn reader_start_failure_reaps_the_event_process() {
        use std::os::unix::process::CommandExt;
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap();
        let result = start_reader(&mut child, |_, _| Err(io::Error::other("reader unavailable")));
        assert!(matches!(result, Err(error) if error.to_string() == "reader unavailable"));
        assert!(child.try_wait().unwrap().is_some());
    }

    #[test]
    fn dropped_subscription_can_cancel_verification_before_launch() {
        let engine = Engine::Local(crate::docker::EngineTarget::new("default").unwrap());
        let canceled = AtomicBool::new(true);
        assert_eq!(
            engine.read_with_cancel("version", &["--format", "{{with .Server}}{{json .Os}}{{end}}"], Some(&canceled)),
            Err("Docker read canceled.".into())
        );
    }

    #[test]
    fn event_resume_preserves_subsecond_precision() {
        let engine = Engine::Local(crate::docker::EngineTarget::new("default").unwrap());
        let command = event_command(&engine, Some(1234567890));
        assert!(command
            .argv()
            .ends_with(&["--since".into(), "1.234567890".into()]));
        assert_eq!(parse_event(b"invalid"), None);
    }

    #[test]
    fn dropped_event_records_signal_a_gap_and_allow_later_events() {
        let input = format!(
            "{{\"timeNano\":123,\"label\":\"{}\"}}\ninvalid\n\n{{\"timeNano\":456}}\n",
            "x".repeat(80 * 1024)
        );
        let mut input = input.as_bytes();
        assert_eq!(next_event(&mut input).unwrap(), Some(Event::Gap));
        assert_eq!(next_event(&mut input).unwrap(), Some(Event::Gap));
        assert_eq!(next_event(&mut input).unwrap(), Some(Event::Timed(456, Resource::Unknown)));
        assert_eq!(next_event(&mut input).unwrap(), None);
    }

    #[test]
    fn engine_probe_and_image_events_have_separate_effects() {
        let mut state = EventState::default();
        state.mark_reachable();
        assert!(state.reachable);
        assert!(!state.live);
        let Some(Event::Timed(_, resource)) = parse_event(br#"{"Type":"image","Action":"pull","timeNano":123}"#) else {
            panic!("missing image event");
        };
        state.apply(resource);
        assert_eq!(state.revision(Inventory::Containers), 1);
        assert_eq!(state.revision(Inventory::Images), 2);
        state.apply(Resource::NetworkAttachment);
        assert_eq!(state.revision(Inventory::Containers), 2);
    }

    #[test]
    fn container_health_and_exec_events_do_not_invalidate_unrelated_inventories() {
        let mut state = EventState::default();
        for action in ["exec_start: sh", "health_status: healthy"] {
            let json = format!(r#"{{"Type":"container","Action":"{action}","timeNano":123}}"#);
            let Some(Event::Timed(_, resource)) = parse_event(json.as_bytes()) else { panic!("event missing") };
            state.apply(resource);
        }
        assert_eq!(state.revision(Inventory::Containers), 1);
        assert_eq!(state.revision(Inventory::Images), 0);
        assert_eq!(state.revision(Inventory::Volumes), 0);
    }

    #[test]
    fn unavailable_event_worker_clears_seeded_reachability() {
        let mut state = EventState { reachable: true, connections: 1, ..Default::default() };
        assert!(state.mark_unreachable());
        assert!(!state.mark_unreachable());
        assert!(!state.reachable && !state.live);
        assert_eq!(state.connections, 1);
    }
}
