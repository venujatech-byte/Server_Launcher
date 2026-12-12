//! Track Docker job targets, state transitions, execution, and reconciliation details.

pub(super) mod view;
mod build_steps;
mod history;
mod output;
mod mutations;
mod queue;
#[cfg(test)]
mod tests;

pub use output::JobOutput;
pub(super) use mutations::Mutations;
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

impl JobDetails {
    pub(super) fn new(label: String, probe: Probe) -> Self {
        Self { label, probe }
    }

    fn from_args(operation: &str, args: &[&str]) -> Self {
        let child = args.first().copied().unwrap_or("");
        let operands = args
            .iter()
            .position(|arg| *arg == "--")
            .map_or(&[][..], |index| &args[index + 1..]);
        let operand = |index: usize| operands.get(index).copied().unwrap_or("");
        let named = |flag| {
            args.windows(2)
                .find(|pair| pair[0] == flag)
                .map_or("", |pair| pair[1])
        };
        let (label, subject, probe) = match (operation, child) {
            ("container", "create") => {
                let name = named("--name");
                ("Create container", name, Probe::ContainerName(name.into()))
            }
            ("container", action) if super::valid_container_id(operand(0)) => {
                let verb = match action {
                    "start" => "Start container",
                    "stop" => "Stop container",
                    "restart" => "Restart container",
                    "pause" => "Pause container",
                    "unpause" => "Unpause container",
                    "rename" => "Rename container",
                    "rm" => "Remove container",
                    _ => "Container operation",
                };
                let id = operand(0);
                (verb, &id[..12], Probe::Container(id.into()))
            }
            ("image", action @ ("pull" | "push" | "tag" | "rm")) => {
                let verb = match action {
                    "pull" => "Pull image",
                    "push" => "Push image",
                    "tag" => "Tag image",
                    _ => "Remove image",
                };
                let reference = operand(if action == "tag" { 1 } else { 0 });
                (verb, reference, Probe::Image(reference.into()))
            }
            ("volume", action @ ("create" | "rm")) => {
                let name = operand(0);
                (
                    if action == "create" {
                        "Create volume"
                    } else {
                        "Remove volume"
                    },
                    name,
                    Probe::Volume(name.into()),
                )
            }
            ("network", action @ ("create" | "rm" | "connect" | "disconnect")) => {
                let name = operand(0);
                let verb = match action {
                    "create" => "Create network",
                    "rm" => "Remove network",
                    "connect" => "Connect container to network",
                    _ => "Disconnect container from network",
                };
                let probe = match action {
                    "create" => Probe::NetworkName(name.into()),
                    "rm" => Probe::Network(name.into()),
                    _ => Probe::NetworkAttachment {
                        network: name.into(),
                        container: operand(1).into(),
                    },
                };
                (verb, name, probe)
            }
            ("buildx", "prune") => ("Prune build cache", named("--filter"), Probe::Engine),
            ("login", _) => ("Registry login", operand(0), Probe::Engine),
            _ => (operation, "", Probe::Engine),
        };
        let subject = subject
            .chars()
            .filter(|ch| !ch.is_control())
            .take(180)
            .collect::<String>();
        Self::new(
            if subject.is_empty() {
                label.to_owned()
            } else {
                format!("{label} · {subject}")
            },
            probe,
        )
    }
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
        if self.snapshot().state != JobState::Succeeded {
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
    Login(zeroize::Zeroizing<String>),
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

impl Pending {
    fn run(self) {
        {
            let mut data = self.job.data.lock().unwrap();
            if data.state == JobState::Canceled {
                return;
            }
            self.job.change_state(&mut data, JobState::Running);
            data.started_at = Some(SystemTime::now());
        }
        self.job.mirror_build(&format!(
            "Building on {}",
            self.job.snapshot().target.label()
        ));
        self.job.live.lock().unwrap().stage = "Checking prerequisites";
        self.job.persist_history();
        self.job.wake();
        let check = self.preflight.map_or(Ok(()), |check| check());
        if check.is_err() || self.job.cancel_requested() {
            let mut data = self.job.data.lock().unwrap();
            data.finished_at = Some(SystemTime::now());
            if self.job.cancel_requested() {
                self.job.change_state(&mut data, JobState::Canceled);
            } else if let Err(error) = check {
                self.job.change_state(&mut data, JobState::Failed);
                data.output = redact(error.as_bytes(), &[]).into();
            }
            let state = data.state;
            drop(data);
            self.job.mirror_build(super::builds::state(state));
            self.job.persist_history();
            self.job.wake();
            return;
        }
        self.job.live.lock().unwrap().stage = "Starting engine command";
        let recorded_in_runner = matches!(&self.input, Input::None | Input::Create(_));
        let mut output_policy = self.output;
        let result = match self.input {
            Input::Login(secret) => {
                super::registry::login_process(self.command, secret, &self.job, self.timeout)
            }
            Input::Archive(archive) => archive.run(&self.job, self.timeout),
            Input::Build(request) => request.run(&self.job, self.timeout),
            Input::Create(request) => request.run(&self.job, self.timeout),
            Input::None => {
                let output = std::mem::replace(&mut output_policy, JobOutput::Hidden);
                capture_job(self.command, self.timeout, &self.job, output, Stdio::null())
            }
        };
        let dispatched = self.job.live.lock().unwrap().dispatched;
        let mut data = self.job.data.lock().unwrap();
        data.finished_at = Some(SystemTime::now());
        let (state, output) = match result {
            Ok(output) => {
                let state = if output.status.success() {
                    JobState::Succeeded
                } else if output.status.code().is_none()
                    || (self.remote && output.status.code() == Some(255))
                {
                    JobState::Unknown
                } else {
                    JobState::Failed
                };
                let mut bytes = output.stdout;
                bytes.extend_from_slice(b"\n");
                bytes.extend_from_slice(&output.stderr);
                (
                    state,
                    if recorded_in_runner {
                        String::from_utf8_lossy(&bytes).trim().to_owned()
                    } else {
                        output_policy.render(&bytes)
                    },
                )
            }
            Err(_) if !dispatched && self.job.cancel_requested() => {
                (JobState::Canceled, String::new())
            }
            Err(error)
                if !dispatched
                    && matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                    ) =>
            {
                (
                    JobState::Failed,
                    "Could not launch the Docker command.".into(),
                )
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::AlreadyExists | io::ErrorKind::InvalidInput
                ) =>
            {
                (JobState::Failed, error.to_string())
            }
            Err(_) if !dispatched => (
                JobState::Failed,
                "Could not prepare or launch the Docker command.".into(),
            ),
            // A killed client or lost connection does not establish what the engine did.
            Err(error) => {
                let (_, live) = self.job.activity();
                let mut text = if error.kind() == io::ErrorKind::FileTooLarge {
                    "Client output exceeded the capture limit. Engine outcome could not be confirmed."
                } else {
                    "Engine outcome could not be confirmed."
                }
                .to_owned();
                if !live.trim().is_empty() {
                    text.push_str("\n\n");
                    text.push_str(&live);
                }
                text.truncate(text.floor_char_boundary(OUTPUT_LIMIT));
                (JobState::Unknown, text)
            }
        };
        self.job.change_state(&mut data, state);
        data.output = output.into();
        drop(data);
        self.job.mirror_build(super::builds::state(state));
        self.job.persist_history();
        self.job.wake();
    }
}
