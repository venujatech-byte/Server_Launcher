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
#[cfg(test)]
mod tests;

pub use output::JobOutput;
pub(super) use {backend::unused_name, mutations::Mutations};
pub use queue::JobQueue;
pub(super) use output::{capture_job, redact};
use output::OUTPUT_LIMIT;

use super::{DockerCommand, EngineTarget, SshEngine};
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
        match self {
            Self::Local(target) => JobTarget {
                machine: JobTarget::machine_name(None),
                endpoint: target.context().into(),
            },
            Self::Remote(engine) => remote_target(engine),
        }
    }
}

fn remote_target(engine: &SshEngine) -> JobTarget {
    JobTarget {
        machine: JobTarget::machine_name(Some(&engine.host)),
        endpoint: engine.endpoint.context().into(),
    }
}

pub enum JobEngine<'a> {
    Local(&'a EngineTarget),
    Ssh(&'a SshEngine),
}

impl JobEngine<'_> {
    fn prepare(self, operation: &str, args: &[&str]) -> (JobTarget, Command) {
        match self {
            Self::Local(target) => (
                JobTarget {
                    machine: JobTarget::machine_name(None),
                    endpoint: target.context().into(),
                },
                DockerCommand::new(target, operation)
                    .args(args.iter().copied())
                    .to_command(),
            ),
            Self::Ssh(engine) => {
                let docker =
                    DockerCommand::new(&engine.endpoint, operation).args(args.iter().copied());
                let command =
                    super::remote_binary_command(engine, &super::remote_docker_command(&docker));
                (remote_target(engine), command)
            }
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

type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
pub struct Job {
    wake: Option<Wake>,
    history_key: Option<u64>,
    revision: Arc<AtomicU64>,
    data: Arc<Mutex<JobSnapshot>>,
    cancel: Arc<AtomicBool>,
    live: Arc<Mutex<Live>>,
    build: Option<Arc<Mutex<super::builds::Progress>>>,
    queue: Weak<Mutex<VecDeque<Pending>>>,
    history: Weak<history::History>,
}

#[derive(Default)]
struct Live {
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
        self.data.lock().unwrap().clone()
    }

    pub(super) fn state(&self) -> JobState {
        self.data.lock().unwrap().state
    }

    pub(super) fn state_on(&self, target: &JobTarget) -> Option<JobState> {
        let data = self.data.lock().unwrap();
        (&data.target == target).then_some(data.state)
    }

    fn change_state(&self, data: &mut JobSnapshot, state: JobState) {
        data.state = state;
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
        let mut data = self.data.lock().unwrap();
        match data.state {
            JobState::Queued => {
                self.change_state(&mut data, JobState::Canceled);
                data.finished_at = Some(SystemTime::now());
                // Release the state lock before removing the queued payload.
                drop(data);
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

pub(super) type Preflight = Box<dyn FnOnce() -> Result<(), String> + Send>;

enum Input {
    None,
    Create(super::create::EnvironmentCreate),
    Login(zeroize::Zeroizing<String>, super::sudo::Access),
    Archive(super::archives::Archive),
    Build(super::builds::Request),
}

struct Pending {
    job: Job,
    command: Command,
    timeout: Duration,
    remote: bool,
    output: JobOutput,
    preflight: Option<Preflight>,
    input: Input,
}
