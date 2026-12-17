//! Track Docker job targets, state transitions and cancellation.

pub(super) mod view;
mod backend;
mod build_steps;
mod details;
mod worker;
mod history;
mod output;
mod mutations;
mod queue;
mod retirement;
#[cfg(test)]
mod tests;

pub use output::JobOutput;
pub(super) use {backend::unused_name, mutations::Mutations};
pub use queue::JobQueue;
pub(crate) use retirement::LocalJobRetirement;
pub(super) use output::{capture_job, redact, sensitive, Tail};
use output::OUTPUT_LIMIT;

use super::{DockerCommand, EngineTarget, SshEngine};
use crate::launcher_logs::{self, Level, Machine, Source};
use std::{
    collections::{HashMap, VecDeque},
    io::{self, Read},
    process::{Command, Output, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex, Weak,
    },
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Debug, Eq, Hash, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct JobTarget {
    machine: String,
    endpoint: String,
}

impl JobTarget {
    pub(super) fn machine_name(host: Option<&crate::config::SshRemoteHost>) -> String {
        host.map_or_else(|| "This PC".into(), |host| format!("{}@{}:{}", host.user.trim(), host.host.trim(), host.port))
    }

    pub(super) fn label(&self) -> String {
        format!("{} · {}", self.machine, self.endpoint)
    }
}

impl super::Engine {
    pub(super) fn job_engine(&self) -> JobEngine<'_> {
        match self {
            Self::Local(target) => JobEngine::Local(target),
            Self::Remote(engine) => JobEngine::Ssh(engine),
        }
    }

    pub(super) fn job_target(&self) -> JobTarget {
        self.job_engine().job_target()
    }
}

pub enum JobEngine<'a> {
    Local(&'a EngineTarget),
    Ssh(&'a SshEngine),
}

impl JobEngine<'_> {
    fn target(&self) -> &EngineTarget {
        match self {
            Self::Local(target) => target,
            Self::Ssh(engine) => &engine.endpoint,
        }
    }

    fn job_target(&self) -> JobTarget {
        let host = match self {
            Self::Local(_) => None,
            Self::Ssh(engine) => Some(&engine.host),
        };
        JobTarget {
            machine: JobTarget::machine_name(host),
            endpoint: self.target().context().into(),
        }
    }

    fn prepare(&self, operation: &str, args: &[&str]) -> Command {
        let docker = DockerCommand::new(self.target(), operation).args(args.iter().copied());
        match self {
            Self::Local(_) => docker.to_command(),
            Self::Ssh(engine) => super::remote_binary_command(engine, &super::remote_docker_command(&docker)),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Succeeded,
    Failed,
    Canceled,
    Unknown,
}

impl JobState {
    pub(in crate::docker) fn active(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }

    pub(in crate::docker) fn label(self, unknown: &'static str) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Running => "Running",
            Self::Succeeded => "Succeeded",
            Self::Failed => "Failed",
            Self::Canceled => "Canceled",
            Self::Unknown => unknown,
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) enum Probe {
    Container(String),
    ContainerName(String),
    Image(String),
    Volume(String),
    Network(String),
    NetworkName(String),
    NetworkAttachment { network: String, container: String },
    Compose(super::compose::Project),
    Engine,
}

#[derive(Clone)]
pub(super) struct JobDetails {
    pub(super) label: String,
    pub(super) probe: Probe,
}

#[derive(Clone)]
pub struct JobSnapshot {
    pub target: JobTarget,
    pub operation: String,
    pub(super) id: u64,
    pub(super) details: JobDetails,
    pub state: JobState,
    pub queued_at: SystemTime,
    pub started_at: Option<SystemTime>,
    pub finished_at: Option<SystemTime>,
    pub output: Arc<str>,
}

impl JobSnapshot {
    // Labels, arguments, endpoints and output may all contain secrets. Only
    // allow fixed operation names, a numeric job ID and the typed state.
    fn log_notice(&self) -> (Level, String) {
        let action = match self.operation.as_str() {
            op @ ("build" | "check Dockerfile" | "restart engine" | "login" | "logout"
                | "create" | "start" | "stop" | "restart" | "pause" | "unpause" | "rename"
                | "rm" | "pull" | "push" | "tag" | "connect" | "disconnect" | "import" | "export"
                | "Compose Build" | "Compose Pull" | "Compose Up" | "Compose Down"
                | "Compose Stop" | "Compose Restart") => op,
            "buildx" => "build cache",
            _ => "operation",
        };
        let level = match self.state {
            JobState::Failed => Level::Error,
            JobState::Canceled | JobState::Unknown => Level::Warn,
            _ => Level::Info,
        };
        (level, format!("Docker job #{} ({action}): {}", self.id, self.state.label("Unknown")))
    }
}

type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
pub struct Job {
    // Runtime routing only. Restoring history must not replay notifications.
    log_machine: Option<Machine>,
    wake: Option<Wake>,
    history_key: Option<u64>,
    revision: Arc<AtomicU64>,
    data: Arc<Mutex<Arc<JobSnapshot>>>,
    cancel: Arc<AtomicBool>,
    live: Arc<Mutex<Live>>,
    build: Option<Arc<Mutex<super::builds::Progress>>>,
    queue: Weak<Mutex<VecDeque<Pending>>>,
    history: Weak<history::History>,
    local_capture: Option<Arc<retirement::Captures>>,
}

#[derive(Default)]
struct Live {
    history_removed: bool,
    stage: &'static str,
    dispatched: bool,
    output: Arc<str>,
}

impl Job {
    pub(in crate::docker) fn wake(&self) {
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    fn persist_history(&self) {
        if let Some(history) = self.history.upgrade() {
            history.record(self);
        }
    }

    pub fn snapshot(&self) -> JobSnapshot {
        self.data.lock().unwrap().as_ref().clone()
    }

    pub(super) fn shared_snapshot(&self) -> Arc<JobSnapshot> {
        Arc::clone(&self.data.lock().unwrap())
    }

    pub(super) fn state(&self) -> JobState {
        self.data.lock().unwrap().state
    }

    pub(super) fn state_on(&self, target: &JobTarget) -> Option<JobState> {
        let data = self.data.lock().unwrap();
        (&data.target == target).then_some(data.state)
    }

    fn record_state(&self, data: &JobSnapshot) {
        let Some(machine) = &self.log_machine else { return };
        let (level, notice) = data.log_notice();
        match machine {
            Machine::Local => launcher_logs::record(level, Source::System, None, notice),
            Machine::Remote(id) => launcher_logs::record_remote(level, Source::System, id, None, notice),
        }
    }

    fn change_state(&self, data: &mut JobSnapshot, state: JobState) {
        data.state = state;
        self.record_state(data);
        self.revision.fetch_add(1, Ordering::Release);
    }

    pub(super) fn cancel_requested(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    pub(super) fn cancel_flag(&self) -> &AtomicBool {
        &self.cancel
    }

    pub(super) fn spawn_engine(&self, command: &mut Command) -> io::Result<std::process::Child> {
        if self.cancel_requested() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let child = command.spawn()?;
        let mut live = self.live.lock().unwrap();
        live.dispatched = true;
        live.stage = "Running on engine";
        drop(live);
        self.wake();
        Ok(child)
    }

    pub(super) fn activity(&self) -> (&'static str, Arc<str>) {
        let live = self.live.lock().unwrap();
        (live.stage, Arc::clone(&live.output))
    }

    pub(super) fn build_progress(&self) -> Option<String> {
        let progress = self.build.as_ref()?.lock().ok()?;
        progress.summary.clone()
    }

    pub(super) fn build_output(&self) -> Option<Arc<str>> {
        self.build.as_ref()?.lock().ok()?.job_output.clone()
    }

    pub(super) fn built_image(&self) -> Option<String> {
        if self.state() != JobState::Succeeded {
            return None;
        }
        self.build.as_ref()?.lock().ok()?.image_id()
    }

    fn mirror_build(&self, text: &str) {
        if let Some(progress) = &self.build {
            progress.lock().unwrap().mirror(text);
        }
    }

    pub fn cancel(&self) {
        let mut guard = self.data.lock().unwrap();
        match guard.state {
            JobState::Queued => {
                let data = Arc::make_mut(&mut guard);
                self.change_state(data, JobState::Canceled);
                data.finished_at = Some(SystemTime::now());
                // Release the state lock before removing the queued payload.
                drop(guard);
                if let Some(queue) = self.queue.upgrade() {
                    queue.lock().unwrap().retain(|pending| !Arc::ptr_eq(&pending.job.data, &self.data));
                }
                self.mirror_build("Canceled before the build started.");
                self.persist_history();
                self.wake();
            }
            JobState::Running => self.cancel.store(true, Ordering::Release),
            _ => {}
        }
    }
}
pub(super) type Preflight = Box<dyn FnOnce(&AtomicBool) -> Result<(), String> + Send>;

enum Task {
    Command(Command),
    Create(super::create::EnvironmentCreate),
    Login(Command, zeroize::Zeroizing<String>, super::sudo::Access),
    Archive(super::archives::Archive),
    Build(super::builds::Request),
}

struct Pending {
    job: Job,
    timeout: Duration,
    remote: bool,
    output: JobOutput,
    preflight: Option<Preflight>,
    task: Task,
}
