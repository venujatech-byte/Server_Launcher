//! Serialize mutations per engine and remove canceled pending jobs immediately.

use super::*;

#[derive(Default)]
pub struct JobQueue {
    workers: HashMap<JobTarget, Worker>,
    records: VecDeque<Job>,
    next_id: u64,
    revision: Arc<AtomicU64>,
    wake: Option<Wake>,
    history: Option<Arc<history::History>>,
    history_error: Option<String>,
    history_retry_at: Option<Instant>,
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
        std::thread::Builder::new()
            .name("docker-jobs".into())
            .spawn(move || {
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
    pub(in crate::docker) fn with_history(path: &std::path::Path) -> Self {
        let mut queue = Self::default();
        match history::History::open(path, &queue.revision) {
            Ok((history, records)) => {
                queue.next_id = records
                    .iter()
                    .map(|job| job.snapshot().id)
                    .max()
                    .map_or(0, |id| id.saturating_add(1));
                queue.records = records;
                queue.history = Some(Arc::new(history));
            }
            Err(error) => {
                queue.history_error = Some(format!("Could not open Docker job history: {error}"))
            }
        }
        queue
    }

    pub(super) fn history_error(&self) -> Option<String> {
        self.history_error
            .clone()
            .or_else(|| self.history.as_ref()?.error())
    }

    pub(in crate::docker) fn retry_history(&mut self, ctx: &egui::Context) {
        let Some(history) = &self.history else { return };
        if history.error().is_none() {
            self.history_retry_at = None;
            return;
        }
        let now = Instant::now();
        let retry_at = *self.history_retry_at.get_or_insert(now + Duration::from_secs(1));
        if now >= retry_at {
            history.flush();
            self.history_retry_at = None;
        }
        if history.error().is_some() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    pub(in crate::docker) fn wake_on_change(
        &mut self,
        callback: impl Fn() + Send + Sync + 'static,
    ) {
        self.wake.get_or_insert_with(|| Arc::new(callback));
    }

    pub(in crate::docker) fn records(&self) -> &VecDeque<Job> {
        &self.records
    }

    pub(in crate::docker) fn record_engine_restart(
        &mut self,
        machine: String,
        started: SystemTime,
        result: Result<&str, &str>,
    ) {
        let id = self.next_id;
        let Some(next_id) = id.checked_add(1) else { return };
        self.next_id = next_id;
        let (state, output) = match result {
            Ok(message) => (JobState::Succeeded, message),
            Err(message) => (JobState::Failed, message),
        };
        self.track(Job {
            wake: self.wake.clone(),
            history_key: getrandom::u64().ok(),
            revision: Arc::clone(&self.revision),
            data: Arc::new(Mutex::new(JobSnapshot {
                target: JobTarget { machine, endpoint: "docker.service".into() },
                operation: "restart engine".into(),
                id,
                details: JobDetails::new("Restart Docker".into(), Probe::Engine),
                state,
                queued_at: started,
                started_at: Some(started),
                finished_at: Some(SystemTime::now()),
                output: redact(output.as_bytes(), &[]).into(),
            })),
            cancel: Arc::default(),
            live: Arc::default(),
            build: None,
            queue: Weak::new(),
            history: Weak::new(),
        });
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    pub(super) fn clear_finished(&mut self, machine: &str) {
        let mut removed = Vec::new();
        self.records.retain(|job| {
            let snapshot = job.snapshot();
            let clear = snapshot.target.machine == machine
                && matches!(snapshot.state, JobState::Succeeded | JobState::Failed | JobState::Canceled);
            if clear {
                removed.push(job.clone());
            }
            !clear
        });
        self.revision.fetch_add(1, Ordering::Release);
        if let Some(history) = &self.history {
            history.remove(&removed);
        }
    }

    pub(in crate::docker) fn submit_create(
        &mut self,
        engine: &super::super::Engine,
        args: Vec<String>,
        environment: zeroize::Zeroizing<String>,
    ) -> io::Result<Job> {
        let target = match engine {
            super::super::Engine::Local(target) => JobEngine::Local(target),
            super::super::Engine::Remote(engine) => JobEngine::Ssh(engine),
        };
        let argv = args.iter().map(String::as_str).collect::<Vec<_>>();
        let input = if environment.is_empty() {
            Input::None
        } else {
            Input::Create(super::super::create::EnvironmentCreate {
                engine: engine.clone(),
                args: args.clone(),
                environment,
            })
        };
        self.enqueue(
            target,
            "container",
            &argv,
            Duration::from_secs(90),
            JobOutput::Hidden,
            None,
            input,
        )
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

    pub(in crate::docker) fn submit_checked(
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

    pub(in crate::docker) fn submit_login(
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

    pub(in crate::docker) fn submit_archive(
        &mut self,
        engine: JobEngine<'_>,
        archive: super::super::archives::Archive,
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

    pub(in crate::docker) fn submit_build(
        &mut self,
        engine: JobEngine<'_>,
        request: super::super::builds::Request,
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

    pub(in crate::docker) fn submit_compose(
        &mut self,
        engine: &super::super::Engine,
        command: Command,
        operation: &str,
        project: &super::super::compose::Project,
        timeout: Duration,
        preflight: Preflight,
    ) -> io::Result<Job> {
        self.enqueue_prepared(
            engine.job_target(),
            matches!(engine, super::super::Engine::Remote(_)),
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
        let pending = Arc::clone(&worker.pending);
        let mut pending = pending.lock().unwrap();
        if pending.len() >= 16 {
            return Err(io::Error::other("Docker job queue is full"));
        }
        let id = self.next_id;
        self.next_id = id
            .checked_add(1)
            .ok_or_else(|| io::Error::other("Docker job ID limit reached"))?;
        let build = match &input {
            Input::Build(request) => Some(request.job_progress()),
            _ => None,
        };
        let job = Job {
            wake: self.wake.clone(),
            history_key: getrandom::u64().ok(),
            revision: Arc::clone(&self.revision),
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
            history: self.history.as_ref().map_or_else(Weak::new, Arc::downgrade),
        };
        // A pending wake-up covers every item in the queue.
        if matches!(
            worker.ready.try_send(()),
            Err(mpsc::TrySendError::Disconnected(()))
        ) {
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
        self.track(job.clone());
        drop(pending);
        job.wake();
        Ok(job)
    }

    fn track(&mut self, job: Job) {
        while self.records.len() >= history::LIMIT {
            let Some(index) = self.records.iter().position(|job| {
                !matches!(job.snapshot().state, JobState::Queued | JobState::Running)
            }) else {
                break;
            };
            self.records.remove(index);
        }
        if let Some(history) = &self.history {
            history.record(&job);
        }
        self.records.push_back(job);
        self.revision.fetch_add(1, Ordering::Release);
    }
}
