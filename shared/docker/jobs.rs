use super::{DockerCommand, EngineTarget, SshEngine};
use std::{
    collections::{HashMap, VecDeque},
    io::{self, Read},
    process::{Command, Output, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex, Weak,
    },
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct JobTarget {
    machine: String,
    endpoint: String,
}

impl JobTarget {
    pub(super) fn label(&self) -> String {
        format!("{} · {}", self.machine, self.endpoint)
    }
}

impl super::Engine {
    pub(super) fn job_target(&self) -> JobTarget {
        match self {
            Self::Local(target) => JobTarget {
                machine: "This PC".into(),
                endpoint: target.context().into(),
            },
            Self::Remote(engine) => remote_target(engine),
        }
    }
}

fn remote_target(engine: &SshEngine) -> JobTarget {
    let host = &engine.host;
    JobTarget {
        machine: format!("{}@{}:{}", host.user.trim(), host.host.trim(), host.port),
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
                    machine: "This PC".into(),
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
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

#[derive(Clone)]
pub struct Job {
    data: Arc<Mutex<JobSnapshot>>,
    cancel: Arc<AtomicBool>,
    live: Arc<Mutex<Live>>,
    build: Option<Arc<Mutex<super::builds::Progress>>>,
    queue: Weak<Mutex<VecDeque<Pending>>>,
}

#[derive(Default)]
struct Live {
    stage: &'static str,
    dispatched: bool,
    output: Arc<str>,
}

impl Job {
    pub fn snapshot(&self) -> JobSnapshot {
        self.data.lock().unwrap().clone()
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
                data.state = JobState::Canceled;
                data.finished_at = Some(SystemTime::now());
                drop(data);
                if let Some(queue) = self.queue.upgrade() {
                    queue.lock().unwrap().retain(|pending| !Arc::ptr_eq(&pending.job.data, &self.data));
                }
                self.mirror_build("Canceled before the build started.");
            }
            JobState::Running => self.cancel.store(true, Ordering::Release),
            _ => {}
        }
    }
}

pub enum JobOutput {
    Hidden,
    Redact(Vec<zeroize::Zeroizing<String>>),
}

impl JobOutput {
    fn render(&self, output: &[u8]) -> String {
        match self {
            Self::Hidden => String::new(),
            Self::Redact(secrets) => redact(output, secrets),
        }
    }
}

const OUTPUT_LIMIT: usize = 64 * 1024;

pub(super) fn redact(output: &[u8], secrets: &[zeroize::Zeroizing<String>]) -> String {
    let mut text = String::from_utf8_lossy(output).into_owned();
    for secret in secrets.iter().filter(|value| !value.is_empty()) {
        text = text.replace(secret.as_str(), "[redacted]");
    }
    let mut safe = String::new();
    let mut key_block = false;
    for line in text.lines() {
        let line = line
            .chars()
            .filter(|ch| !ch.is_control() || *ch == '\t')
            .collect::<String>();
        let lower = line.to_ascii_lowercase();
        if lower.contains("-----begin") && lower.contains("private key") {
            key_block = true;
            safe.push_str("[redacted]\n");
            continue;
        }
        if key_block {
            if lower.contains("-----end") && lower.contains("private key") {
                key_block = false;
            }
            continue;
        }
        let markers = [
            "password",
            "passwd",
            "passphrase",
            "token",
            "authorization",
            "credential",
            "secret",
            "private key",
            "api_key",
            "api-key",
            "://",
        ];
        if markers.iter().any(|marker| lower.contains(marker)) {
            safe.push_str("[redacted]\n");
        } else {
            safe.push_str(&line);
            safe.push('\n');
        }
    }
    safe.truncate(safe.floor_char_boundary(OUTPUT_LIMIT));
    safe
}

struct Tail {
    bytes: Vec<u8>,
    clipped: bool,
}

impl Tail {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            clipped: false,
        }
    }

    fn append(&mut self, block: &[u8]) {
        let limit = OUTPUT_LIMIT * 2;
        let block = &block[block.len().saturating_sub(limit)..];
        let drop = (self.bytes.len() + block.len()).saturating_sub(limit);
        self.clipped |= drop > 0;
        self.bytes.drain(..drop);
        self.bytes.extend_from_slice(block);
    }

    fn complete(&self, finished: bool) -> &[u8] {
        // Truncation may start in the middle of a sensitive line.
        let mut bytes = self.bytes.as_slice();
        if self.clipped {
            bytes = bytes
                .splitn(2, |byte| *byte == b'\n')
                .nth(1)
                .unwrap_or_default();
        }
        if !finished {
            return bytes
                .iter()
                .rposition(|byte| *byte == b'\n')
                .map_or(&[], |last| &bytes[..=last]);
        }
        bytes
    }
}

pub(super) fn capture_job(
    mut command: Command,
    timeout: Duration,
    job: &Job,
    policy: JobOutput,
    input: Stdio,
) -> io::Result<Output> {
    command.stdin(input);
    let reader = if matches!(policy, JobOutput::Hidden) {
        command.stdout(Stdio::null()).stderr(Stdio::null());
        None
    } else {
        let (reader, writer) = io::pipe()?;
        command
            .stdout(Stdio::from(writer.try_clone()?))
            .stderr(Stdio::from(writer));
        Some(reader)
    };
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    let mut child = job.spawn_engine(&mut command)?;
    drop(command);
    let (sent, received) = mpsc::channel();
    if let Some(mut reader) = reader {
        let live = Arc::clone(&job.live);
        if let Err(error) = std::thread::Builder::new()
            .name("docker-job-output".into())
            .spawn(move || {
                let mut tail = Tail::new();
                let mut block = [0; 8192];
                let mut published = None;
                loop {
                    match reader.read(&mut block) {
                        Ok(0) | Err(_) => break,
                        Ok(size) => tail.append(&block[..size]),
                    }
                    if published
                        .is_none_or(|time: Instant| time.elapsed() >= Duration::from_millis(125))
                    {
                        live.lock().unwrap().output = policy.render(tail.complete(false)).into();
                        published = Some(Instant::now());
                    }
                }
                let _ = sent.send(policy.render(tail.complete(true)));
            })
        {
            super::stop_stream(&mut child);
            return Err(error);
        }
    } else {
        let _ = sent.send(String::new());
    }
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if !job.cancel_requested() && started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(50))
            }
            result => {
                super::stop_stream(&mut child);
                return Err(result.err().unwrap_or_else(|| {
                    if job.cancel_requested() {
                        io::ErrorKind::Interrupted.into()
                    } else {
                        io::ErrorKind::TimedOut.into()
                    }
                }));
            }
        }
    };
    let stdout = received
        .recv_timeout(Duration::from_millis(250))
        .unwrap_or_default()
        .into_bytes();
    Ok(Output {
        status,
        stdout,
        stderr: Vec::new(),
    })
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
            data.state = JobState::Running;
            data.started_at = Some(SystemTime::now());
        }
        self.job.mirror_build(&format!(
            "Building on {}",
            self.job.snapshot().target.label()
        ));
        self.job.live.lock().unwrap().stage = "Checking prerequisites";
        let check = self.preflight.map_or(Ok(()), |check| check());
        if check.is_err() || self.job.cancel_requested() {
            let mut data = self.job.data.lock().unwrap();
            data.finished_at = Some(SystemTime::now());
            if self.job.cancel_requested() {
                data.state = JobState::Canceled;
            } else if let Err(error) = check {
                data.state = JobState::Failed;
                data.output = redact(error.as_bytes(), &[]).into();
            }
            let state = data.state;
            drop(data);
            self.job.mirror_build(super::builds::state(state));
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
        data.state = state;
        data.output = output.into();
        drop(data);
        self.job.mirror_build(super::builds::state(state));
    }
}

#[derive(Default)]
pub struct JobQueue {
    workers: HashMap<JobTarget, Worker>,
    records: VecDeque<Job>,
    next_id: u64,
}

struct Worker {
    pending: Arc<Mutex<VecDeque<Pending>>>,
    ready: SyncSender<()>,
}

impl Worker {
    fn start() -> io::Result<Self> {
        let pending = Arc::new(Mutex::new(VecDeque::<Pending>::new()));
        let queue = Arc::clone(&pending);
        let (ready, receive) = mpsc::sync_channel(1);
        std::thread::Builder::new().name("docker-jobs".into()).spawn(move || {
            for () in receive {
                loop {
                    let next = queue.lock().unwrap().pop_front();
                    let Some(next) = next else { break };
                    next.run();
                }
            }
        })?;
        Ok(Self { pending, ready })
    }
}

impl JobQueue {
    pub(super) fn records(&self) -> &VecDeque<Job> {
        &self.records
    }

    pub(super) fn submit_create(
        &mut self,
        engine: &super::Engine,
        args: Vec<String>,
        environment: zeroize::Zeroizing<String>,
    ) -> io::Result<Job> {
        let target = match engine {
            super::Engine::Local(target) => JobEngine::Local(target),
            super::Engine::Remote(engine) => JobEngine::Ssh(engine),
        };
        let argv = args.iter().map(String::as_str).collect::<Vec<_>>();
        let input = if environment.is_empty() {
            Input::None
        } else {
            Input::Create(super::create::EnvironmentCreate {
                engine: engine.clone(),
                args: args.clone(),
                environment,
            })
        };
        self.enqueue(target, "container", &argv, Duration::from_secs(90), JobOutput::Hidden, None, input)
    }

    pub fn submit(
        &mut self,
        engine: JobEngine<'_>,
        operation: &'static str,
        args: &[&str],
        timeout: Duration,
        output: JobOutput,
    ) -> io::Result<Job> {
        self.submit_checked(engine, operation, args, timeout, output, None)
    }

    pub(super) fn submit_checked(
        &mut self,
        engine: JobEngine<'_>,
        operation: &'static str,
        args: &[&str],
        timeout: Duration,
        output: JobOutput,
        preflight: Option<Preflight>,
    ) -> io::Result<Job> {
        self.enqueue(
            engine,
            operation,
            args,
            timeout,
            output,
            preflight,
            Input::None,
        )
    }

    pub(super) fn submit_login(
        &mut self,
        engine: JobEngine<'_>,
        args: &[&str],
        secret: zeroize::Zeroizing<String>,
    ) -> io::Result<Job> {
        self.enqueue(
            engine,
            "login",
            args,
            Duration::from_secs(45),
            JobOutput::Hidden,
            None,
            Input::Login(secret),
        )
    }

    pub(super) fn submit_archive(
        &mut self,
        engine: JobEngine<'_>,
        archive: super::archives::Archive,
    ) -> io::Result<Job> {
        self.enqueue(
            engine,
            archive.operation(),
            &[],
            Duration::from_secs(1200),
            JobOutput::Redact(Vec::new()),
            None,
            Input::Archive(archive),
        )
    }

    pub(super) fn submit_build(
        &mut self,
        engine: JobEngine<'_>,
        request: super::builds::Request,
        check: bool,
    ) -> io::Result<Job> {
        self.enqueue(
            engine,
            if check { "check Dockerfile" } else { "build" },
            &[],
            Duration::from_secs(1800),
            JobOutput::Redact(Vec::new()),
            None,
            Input::Build(request),
        )
    }

    fn enqueue(
        &mut self,
        engine: JobEngine<'_>,
        operation: &'static str,
        args: &[&str],
        timeout: Duration,
        output: JobOutput,
        preflight: Option<Preflight>,
        input: Input,
    ) -> io::Result<Job> {
        let remote = matches!(engine, JobEngine::Ssh(_));
        let (target, command) = engine.prepare(operation, args);
        let label = if matches!(operation, "container" | "image" | "volume" | "network") {
            args.first().copied().unwrap_or(operation)
        } else {
            operation
        };
        let details = match &input {
            Input::Build(request) => request.job_details(),
            Input::Archive(archive) => archive.job_details(),
            _ => JobDetails::from_args(operation, args),
        };
        self.enqueue_prepared(
            target, remote, command, label, details, timeout, output, preflight, input,
        )
    }

    pub(super) fn submit_compose(
        &mut self,
        engine: &super::Engine,
        command: Command,
        operation: &str,
        project: &super::compose::Project,
        timeout: Duration,
        preflight: Preflight,
    ) -> io::Result<Job> {
        self.enqueue_prepared(
            engine.job_target(),
            matches!(engine, super::Engine::Remote(_)),
            command,
            operation,
            JobDetails::new(
                format!("{operation} · {}", project.name),
                Probe::Compose(project.clone()),
            ),
            timeout,
            JobOutput::Hidden,
            Some(preflight),
            Input::None,
        )
    }

    fn enqueue_prepared(
        &mut self,
        target: JobTarget,
        remote: bool,
        command: Command,
        operation: &str,
        details: JobDetails,
        timeout: Duration,
        output: JobOutput,
        preflight: Option<Preflight>,
        input: Input,
    ) -> io::Result<Job> {
        let worker = match self.workers.entry(target.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => entry.insert(Worker::start()?),
        };
        let mut pending = worker.pending.lock().unwrap();
        if pending.len() >= 16 {
            return Err(io::Error::other("Docker job queue is full"));
        }
        let id = self.next_id;
        self.next_id += 1;
        let build = match &input {
            Input::Build(request) => Some(request.job_progress()),
            _ => None,
        };
        let job = Job {
            data: Arc::new(Mutex::new(JobSnapshot {
                target: target.clone(),
                operation: operation.into(),
                id,
                details,
                state: JobState::Queued,
                queued_at: SystemTime::now(),
                started_at: None,
                finished_at: None,
                output: "".into(),
            })),
            cancel: Arc::new(AtomicBool::new(false)),
            live: Arc::new(Mutex::new(Live::default())),
            build,
            queue: Arc::downgrade(&worker.pending),
        };
        // A pending wake-up covers every item in the queue.
        if matches!(worker.ready.try_send(()), Err(mpsc::TrySendError::Disconnected(()))) {
            return Err(io::Error::other("Docker job queue is unavailable"));
        }
        pending.push_back(Pending {
                job: job.clone(),
                command,
                timeout,
                remote,
                output,
                preflight,
                input,
        });
        drop(pending);
        while self.records.len() >= 128 {
            let Some(index) = self.records.iter().position(|job| {
                !matches!(job.snapshot().state, JobState::Queued | JobState::Running)
            }) else {
                break;
            };
            self.records.remove(index);
        }
        self.records.push_back(job.clone());
        Ok(job)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_job(state: JobState) -> Job {
        Job {
            data: Arc::new(Mutex::new(JobSnapshot {
                target: JobTarget {
                    machine: "This PC".into(),
                    endpoint: "default".into(),
                },
                operation: "stop".into(),
                id: 0,
                details: JobDetails::new("Stop container".into(), Probe::Engine),
                state,
                queued_at: SystemTime::now(),
                started_at: None,
                finished_at: None,
                output: "".into(),
            })),
            cancel: Arc::new(AtomicBool::new(false)),
            live: Arc::new(Mutex::new(Live::default())),
            build: None,
            queue: Weak::new(),
        }
    }

    #[test]
    fn cancel_queued_job_records_a_terminal_state() {
        let job = fixture_job(JobState::Queued);
        job.cancel();
        let snapshot = job.snapshot();
        assert_eq!(snapshot.state, JobState::Canceled);
        assert!(snapshot.started_at.is_none());
        assert!(snapshot.finished_at.is_some());
    }

    #[test]
    fn canceling_pending_jobs_releases_capacity_while_the_worker_is_busy() {
        let engine = EngineTarget::new("fixture").unwrap();
        let mut queue = JobQueue::default();
        let (entered, busy) = mpsc::channel();
        let (release, wait) = mpsc::channel::<()>();
        queue.submit_checked(JobEngine::Local(&engine), "version", &[], Duration::from_secs(1),
            JobOutput::Hidden, Some(Box::new(move || {
                entered.send(()).unwrap();
                let _ = wait.recv();
                Err("Fixture stopped before dispatch".into())
            }))).unwrap();
        busy.recv_timeout(Duration::from_secs(2)).unwrap();
        let mut submit = || queue.submit_checked(JobEngine::Local(&engine), "version", &[],
            Duration::from_secs(1), JobOutput::Hidden,
            Some(Box::new(|| Err("Fixture stopped before dispatch".into()))));
        let jobs = (0..16).map(|_| submit().unwrap()).collect::<Vec<_>>();
        assert!(submit().is_err());
        jobs[0].cancel();
        assert!(submit().is_ok());
        drop(release);
    }

    #[test]
    fn engine_dispatch_is_recorded_only_after_spawn() {
        let test_binary = std::env::current_exe().unwrap();
        let canceled = fixture_job(JobState::Running);
        canceled.cancel();
        let error = canceled
            .spawn_engine(Command::new(&test_binary).arg("--help"))
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert!(!canceled.live.lock().unwrap().dispatched);

        let running = fixture_job(JobState::Running);
        let mut child = running
            .spawn_engine(Command::new(test_binary).arg("--help").stdout(Stdio::null()))
            .unwrap();
        assert!(child.wait().unwrap().success());
        assert!(running.live.lock().unwrap().dispatched);
    }

    #[test]
    fn network_creation_records_a_name_even_if_it_looks_like_an_id() {
        let name = "a".repeat(64);
        let create = JobDetails::from_args("network", &["create", "--", &name]);
        let remove = JobDetails::from_args("network", &["rm", "--", &name]);
        assert_eq!(create.probe, Probe::NetworkName(name.clone()));
        assert_eq!(remove.probe, Probe::Network(name));
    }

    #[test]
    fn live_tail_does_not_publish_an_incomplete_credential_line() {
        let mut tail = Tail::new();
        tail.append(b"pulling layers\nAuthorization: Bear");
        assert_eq!(tail.complete(false), b"pulling layers\n");
        tail.append(b"er super-secret-value\n");
        let output = redact(tail.complete(true), &[]);
        assert!(output.contains("pulling layers"));
        assert!(!output.contains("super-secret-value"));
        assert!(!redact(
            b"-----BEGIN PRIVATE KEY-----\nbase64-material\n-----END PRIVATE KEY-----\n",
            &[]
        )
        .contains("base64-material"));
    }

    #[test]
    fn hidden_output_stays_private_and_known_secrets_are_redacted() {
        assert_eq!(JobOutput::Hidden.render(b"secret"), "");
        let policy = JobOutput::Redact(vec![zeroize::Zeroizing::new("secret".into())]);
        assert_eq!(policy.render(b"token: secret"), "[redacted]\n");
        assert!(!policy.render(b"plain secret line").contains("plain secret"));
        assert!(!policy.render(b"authorization: plain").contains("plain"));
        assert!(policy.render("☃".repeat(30_000).as_bytes()).len() <= 64 * 1024);
    }
}
