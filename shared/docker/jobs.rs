use super::{DockerCommand, EngineTarget, SshEngine};
use std::{
    collections::HashMap,
    io,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex,
    },
    time::{Duration, SystemTime},
};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct JobTarget {
    machine: String,
    endpoint: String,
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
                let command = crate::remote::build_ssh_command(
                    &engine.host,
                    &super::remote_docker_command(&docker),
                );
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

#[derive(Clone)]
pub struct JobSnapshot {
    pub target: JobTarget,
    pub operation: String,
    pub state: JobState,
    pub queued_at: SystemTime,
    pub started_at: Option<SystemTime>,
    pub finished_at: Option<SystemTime>,
    pub output: String,
}

#[derive(Clone)]
pub struct Job {
    data: Arc<Mutex<JobSnapshot>>,
    cancel: Arc<AtomicBool>,
}

impl Job {
    pub fn snapshot(&self) -> JobSnapshot {
        self.data.lock().unwrap().clone()
    }

    pub fn cancel(&self) {
        let mut data = self.data.lock().unwrap();
        match data.state {
            JobState::Queued => {
                data.state = JobState::Canceled;
                data.finished_at = Some(SystemTime::now());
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
            Self::Redact(secrets) => {
                let mut output = String::from_utf8_lossy(output).into_owned();
                for secret in secrets.iter().filter(|value| !value.is_empty()) {
                    output = output.replace(secret.as_str(), "[redacted]");
                }
                output.truncate(output.floor_char_boundary(64 * 1024));
                output
            }
        }
    }
}

pub(super) type Preflight = Box<dyn FnOnce() -> Result<(), String> + Send>;

enum Input {
    None,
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
        let check = self.preflight.map_or(Ok(()), |check| check());
        if check.is_err() || self.job.cancel.load(Ordering::Acquire) {
            let mut data = self.job.data.lock().unwrap();
            data.finished_at = Some(SystemTime::now());
            match check {
                Ok(()) => data.state = JobState::Canceled,
                Err(error) => {
                    data.state = JobState::Failed;
                    data.output = error;
                }
            }
            return;
        }
        let result = match self.input {
            Input::Login(secret) => {
                super::registry::login_process(self.command, secret, &self.job.cancel, self.timeout)
            }
            Input::Archive(archive) => archive.run(&self.job.cancel, self.timeout),
            Input::Build(request) => request.run(&self.job.cancel, self.timeout),
            Input::None => crate::remote::docker_process_output(
                self.command,
                self.timeout,
                Some(&self.job.cancel),
                None,
            ),
        };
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
                (state, self.output.render(&bytes))
            }
            Err(error)
                if matches!(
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
            // A killed client or lost connection does not establish what the engine did.
            Err(_) => (
                JobState::Unknown,
                "Engine outcome could not be confirmed.".into(),
            ),
        };
        data.state = state;
        data.output = output;
    }
}

#[derive(Default)]
pub struct JobQueue {
    workers: HashMap<JobTarget, SyncSender<Pending>>,
}

impl JobQueue {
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
        self.enqueue_prepared(
            target, remote, command, label, timeout, output, preflight, input,
        )
    }

    pub(super) fn submit_compose(
        &mut self,
        engine: &super::Engine,
        command: Command,
        operation: &str,
        timeout: Duration,
        preflight: Preflight,
    ) -> io::Result<Job> {
        self.enqueue_prepared(
            engine.job_target(),
            matches!(engine, super::Engine::Remote(_)),
            command,
            operation,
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
        timeout: Duration,
        output: JobOutput,
        preflight: Option<Preflight>,
        input: Input,
    ) -> io::Result<Job> {
        let job = Job {
            data: Arc::new(Mutex::new(JobSnapshot {
                target: target.clone(),
                operation: operation.into(),
                state: JobState::Queued,
                queued_at: SystemTime::now(),
                started_at: None,
                finished_at: None,
                output: String::new(),
            })),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        if !self.workers.contains_key(&target) {
            let (sender, receiver) = mpsc::sync_channel::<Pending>(16);
            std::thread::Builder::new()
                .name("docker-jobs".into())
                .spawn(move || {
                    for pending in receiver {
                        pending.run();
                    }
                })?;
            self.workers.insert(target.clone(), sender);
        }
        self.workers[&target]
            .try_send(Pending {
                job: job.clone(),
                command,
                timeout,
                remote,
                output,
                preflight,
                input,
            })
            .map_err(|_| io::Error::other("Docker job queue is full or unavailable"))?;
        Ok(job)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_queued_job_records_a_terminal_state() {
        let job = Job {
            data: Arc::new(Mutex::new(JobSnapshot {
                target: JobTarget {
                    machine: "This PC".into(),
                    endpoint: "default".into(),
                },
                operation: "stop".into(),
                state: JobState::Queued,
                queued_at: SystemTime::now(),
                started_at: None,
                finished_at: None,
                output: String::new(),
            })),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        job.cancel();
        let snapshot = job.snapshot();
        assert_eq!(snapshot.state, JobState::Canceled);
        assert!(snapshot.started_at.is_none());
        assert!(snapshot.finished_at.is_some());
    }

    #[test]
    fn hidden_output_stays_private_and_known_secrets_are_redacted() {
        assert_eq!(JobOutput::Hidden.render(b"secret"), "");
        let policy = JobOutput::Redact(vec![zeroize::Zeroizing::new("secret".into())]);
        assert_eq!(policy.render(b"token: secret"), "token: [redacted]");
        assert!(policy.render("☃".repeat(30_000).as_bytes()).len() <= 64 * 1024);
    }
}
