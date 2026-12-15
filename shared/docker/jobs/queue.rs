//! Serialize mutations per engine and remove canceled pending jobs immediately.

use super::*;

impl Job {
    pub(super) fn from_snapshot(data: JobSnapshot, revision: Arc<AtomicU64>, history_key: Option<u64>) -> Self {
        Self {
            data: Arc::new(Mutex::new(Arc::new(data))),
            revision,
            history_key,
            log_machine: None,
            wake: None,
            cancel: Arc::default(),
            live: Arc::default(),
            build: None,
            queue: Weak::new(),
            history: Weak::new(),
            local_capture: None,
        }
    }
}

#[derive(Default)]
pub struct JobQueue {
    workers: HashMap<(JobTarget, bool), Worker>,
    local: retirement::LocalJobs,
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
    joined: std::thread::JoinHandle<()>,
}

impl Worker {
    fn start() -> io::Result<Self> {
        let pending = Arc::new(Mutex::new(VecDeque::<Pending>::new()));
        let queue = Arc::clone(&pending);
        let (ready, receive) = mpsc::sync_channel(1);
        let joined = std::thread::Builder::new()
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
        Ok(Self { pending, ready, joined })
    }
}

impl JobQueue {
    pub(in crate::docker) fn with_history(path: &std::path::Path) -> Self {
        let mut queue = Self::default();
        match history::History::open(path, &queue.revision) {
            Ok((history, records)) => {
                queue.next_id = records
                    .iter()
                    .map(|job| job.data.lock().unwrap().id)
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

    // The first Docker page render / Dockerize submission installs a
    // persistent wake owner. A cleared row or hidden page is not an idle
    // receipt for SSH workers, streams or other untracked engine helpers.
    #[cfg(target_os = "linux")]
    pub(in crate::docker) fn untouched(&self) -> bool {
        self.wake.is_none() && self.workers.is_empty()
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
        host_id: Option<&str>,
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
        let mut job = Job::from_snapshot(JobSnapshot {
            target: JobTarget { machine, endpoint: "docker.service".into() },
            operation: "restart engine".into(),
            id,
            details: JobDetails::new("Restart Docker".into(), Probe::Engine),
            state,
            queued_at: started,
            started_at: Some(started),
            finished_at: Some(SystemTime::now()),
            output: redact(output.as_bytes(), &[]).into(),
        }, Arc::clone(&self.revision), getrandom::u64().ok());
        job.wake = self.wake.clone();
        job.log_machine = Some(host_id.map_or(Machine::Local, |id| Machine::Remote(id.to_owned())));
        self.track(job);
    }

    pub(in crate::docker) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    pub(super) fn clear_finished(&mut self, machine: &str) {
        let mut removed = Vec::new();
        self.records.retain(|job| {
            let snapshot = job.data.lock().unwrap();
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

    pub(super) fn enqueue_prepared(
        &mut self,
        (target, machine): (JobTarget, Machine),
        operation: &str,
        details: JobDetails,
        timeout: Duration,
        output: JobOutput,
        preflight: Option<Preflight>,
        task: Task,
    ) -> io::Result<Job> {
        let remote = matches!(machine, Machine::Remote(_));
        if !remote {
            self.local.ensure_admission()?;
        }
        let worker = match self.workers.entry((target.clone(), remote)) {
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
        let build = match &task {
            Task::Build(request) => Some(request.job_progress()),
            _ => None,
        };
        let mut job = Job::from_snapshot(JobSnapshot {
            target,
            operation: operation.into(),
            id,
            details,
            state: JobState::Queued,
            queued_at: SystemTime::now(),
            started_at: None,
            finished_at: None,
            output: "".into(),
        }, Arc::clone(&self.revision), getrandom::u64().ok());
        job.wake = self.wake.clone();
        job.build = build;
        job.log_machine = Some(machine);
        job.queue = Arc::downgrade(&worker.pending);
        job.history = self.history.as_ref().map_or_else(Weak::new, Arc::downgrade);
        if !remote {
            job.local_capture = Some(self.local.captures.clone());
        }
        // A pending wake-up covers every item in the queue.
        if matches!(
            worker.ready.try_send(()),
            Err(mpsc::TrySendError::Disconnected(()))
        ) {
            return Err(io::Error::other("Docker job queue is unavailable"));
        }
        pending.push_back(Pending {
            job: job.clone(),
            timeout,
            remote,
            output,
            preflight,
            task,
        });
        self.track(job.clone());
        drop(pending);
        job.wake();
        Ok(job)
    }

    pub(super) fn check_submission(
        &mut self,
        remote: bool,
        audited_direct_command: bool,
    ) -> io::Result<()> {
        if !remote {
            self.local.ensure_admission()?;
            if !audited_direct_command {
                // Preparation can itself start a password/input writer. Do
                // not certify this generation even if enqueue later fails.
                self.local.captures.unconfirmed();
            }
        }
        Ok(())
    }

    /// Close only new local admissions. Already accepted jobs retain their
    /// ordinary execution/cancellation, including the queue's current order.
    #[allow(dead_code)] // The ordinary app lock is not routed to this seam.
    pub(crate) fn fence_local_runner(&mut self) {
        self.local.fence();
        for (_, worker) in self.workers.extract_if(|(_, remote), _| !*remote) {
            drop(worker.ready);
            self.local.wait_for(worker.joined);
        }
    }

    #[allow(dead_code)] // The eventual lock caller owns its deadline.
    pub(crate) fn local_runner_retirement(&mut self) -> LocalJobRetirement {
        self.local.poll()
    }

    fn track(&mut self, job: Job) {
        job.record_state(&job.shared_snapshot());
        while self.records.len() >= history::LIMIT {
            let Some(index) = self.records.iter().position(|job| !job.state().active()) else {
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
