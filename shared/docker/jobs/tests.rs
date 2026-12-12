//! Regression tests for job dispatch, cancellation, and redaction.

use super::*;
use super::output::Tail;

fn fixture_job(state: JobState) -> Job {
    Job {
        wake: None,
        history_key: None,
        revision: Arc::default(),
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
        history: Weak::new(),
    }
}

#[test]
fn cancel_queued_job_records_a_terminal_state() {
    let job = fixture_job(JobState::Queued);
    let mut target = job.snapshot().target;
    assert_eq!(job.state_on(&target), Some(JobState::Queued));
    target.endpoint.push_str("-other");
    assert_eq!(job.state_on(&target), None);
    job.cancel();
    assert_eq!(job.state(), JobState::Canceled);
    let snapshot = job.snapshot();
    assert_eq!(snapshot.state, JobState::Canceled);
    assert_eq!(job.revision.load(Ordering::Acquire), 1);
    assert!(snapshot.started_at.is_none());
    assert!(snapshot.finished_at.is_some());
}

#[test]
fn canceling_pending_jobs_releases_capacity_while_the_worker_is_busy() {
    let engine = EngineTarget::new("fixture").unwrap();
    let mut queue = JobQueue::default();
    let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let notified = Arc::clone(&wakes);
    queue.wake_on_change(move || {
        notified.fetch_add(1, Ordering::Relaxed);
    });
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
    let wakes_before_enqueue = wakes.load(Ordering::Relaxed);
    let jobs = (0..16).map(|_| submit().unwrap()).collect::<Vec<_>>();
    assert_eq!(wakes.load(Ordering::Relaxed), wakes_before_enqueue + 16);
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

#[test]
fn json_history_restores_jobs_without_resuming_them() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("docker-jobs.json");
    let (store, _) = history::History::open(&path, &Arc::default()).unwrap();
    let failed = fixture_job(JobState::Failed);
    {
        let mut data = failed.data.lock().unwrap();
        data.id = 5;
        data.output = "Operation failed\nPassword: fixture-secret".into();
    }
    let running = fixture_job(JobState::Running);
    running.data.lock().unwrap().id = 6;
    let queued = fixture_job(JobState::Queued);
    queued.data.lock().unwrap().id = 7;
    let other_pc = fixture_job(JobState::Succeeded);
    {
        let mut data = other_pc.data.lock().unwrap();
        data.id = 8;
        data.target.machine = "fixture@host:22".into();
    }
    for job in [failed, running, queued, other_pc] {
        store.record(&job);
    }
    assert!(store.error().is_none());
    assert!(!std::fs::read_to_string(&path).unwrap().contains("fixture-secret"));

    let mut queue = JobQueue::with_history(&path);
    let records = queue.records();
    assert_eq!(records[0].snapshot().id, 5);
    assert!(records[0].snapshot().output.contains("Operation failed"));
    assert_eq!(records[0].snapshot().state, JobState::Failed);
    assert_eq!(records[1].snapshot().state, JobState::Unknown);
    assert_eq!(records[2].snapshot().state, JobState::Unknown);
    queue.clear_finished("This PC");
    drop(queue);

    let queue = JobQueue::with_history(&path);
    assert_eq!(queue.records().len(), 3);
    assert_eq!(queue.records()[0].snapshot().id, 6);
    assert_eq!(queue.records()[2].snapshot().id, 8);
}

#[test]
fn overlapping_launchers_merge_jobs_after_a_busy_history_lock() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("docker-jobs.json");
    let (first, _) = history::History::open(&path, &Arc::default()).unwrap();
    let prior = fixture_job(JobState::Succeeded);
    first.record(&prior);

    let lock = std::fs::File::create(path.with_extension("lock")).unwrap();
    lock.try_lock().unwrap();
    let (second, restored) = history::History::open(&path, &Arc::default()).unwrap();
    assert_eq!(restored.len(), 1);
    let next = fixture_job(JobState::Failed);
    next.data.lock().unwrap().queued_at = prior.snapshot().queued_at + Duration::from_secs(1);
    second.record(&next);
    assert!(second.error().unwrap().contains("history lock"));

    drop(lock);
    second.flush();
    assert!(second.error().is_none());
    let (_, restored) = history::History::open(&path, &Arc::default()).unwrap();
    assert_eq!(restored.len(), 2);
    assert_ne!(restored[0].snapshot().id, restored[1].snapshot().id);

    first.remove(&[prior]);
    second.record(&next);
    let (_, restored) = history::History::open(&path, &Arc::default()).unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].snapshot().state, JobState::Failed);
}

#[test]
fn completed_engine_restarts_are_saved_with_their_machine() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("docker-jobs.json");
    let mut queue = JobQueue::with_history(&path);
    let machine = "fixture@host:22";
    queue.record_engine_restart(machine.into(), SystemTime::now(), Ok("Service restarted."));
    queue.record_engine_restart(machine.into(), SystemTime::now(), Err("Service unavailable."));
    assert!(queue.history_error().is_none());
    drop(queue);

    let queue = JobQueue::with_history(&path);
    let records = queue.records();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].snapshot().target.machine, machine);
    assert_eq!(records[0].snapshot().state, JobState::Succeeded);
    assert_eq!(records[1].snapshot().state, JobState::Failed);
    assert!(records[1].snapshot().output.contains("Service unavailable."));
}

#[test]
fn resource_actions_release_finished_jobs_once_per_target() {
    let mut actions = Mutations::default();
    let older = fixture_job(JobState::Running);
    let target = older.snapshot().target;
    let latest = fixture_job(JobState::Canceled);
    latest.data.lock().unwrap().id = 1;
    let released = Arc::downgrade(&latest.data);
    let other = fixture_job(JobState::Succeeded);
    other.data.lock().unwrap().target.endpoint = "other".into();
    let second = other.snapshot().target;
    actions.push(older.clone());
    actions.push(latest);
    actions.push(other);

    let update = actions.poll(&target);
    assert!(update.busy && update.changed);
    assert_eq!(update.latest.unwrap().state, JobState::Canceled);
    assert!(released.upgrade().is_none());
    assert!(!actions.poll(&target).changed);
    older.data.lock().unwrap().state = JobState::Succeeded;
    let update = actions.poll(&target);
    assert!(update.changed && !update.busy);
    assert_eq!(update.latest.unwrap().state, JobState::Canceled);
    assert!(actions.poll(&second).changed);
    assert!(!actions.poll(&second).changed);
}

#[test]
fn redaction_handles_invalid_bytes_without_mutating_the_known_secret() {
    let secret = zeroize::Zeroizing::new("fixture".to_owned());
    let output = redact(b"\xff fixture\n", std::slice::from_ref(&secret));
    assert_eq!(output, "� [redacted]\n");
    assert_eq!(secret.as_str(), "fixture");
}

#[test]
fn key_material_stays_hidden_after_the_header_leaves_the_tail() {
    let mut tail = Tail::new();
    tail.append(b"-----BEGIN OPEN");
    tail.append(b"SSH PRIVATE KEY-----\n");
    for _ in 0..4096 {
        tail.append(b"unpublished-material-unpublished-material\n");
    }
    tail.append(b"unfinished");
    assert_eq!(tail.complete(true), b"[redacted]\n");
    tail.append(b"\n-----END OPENSSH PRIVATE KEY-----\nready\n");
    assert_eq!(tail.complete(false), b"[redacted]\nready\n");
}

#[test]
fn job_tail_evicts_whole_lines_before_growing() {
    let mut tail = Tail::new();
    let mut line = vec![b'a'; OUTPUT_LIMIT];
    *line.last_mut().unwrap() = b'\n';
    tail.append(&line);
    tail.append(&line);
    tail.append(b"latest\n");
    assert!(tail.complete(false).ends_with(b"latest\n"));
    assert!(tail.complete(false).len() <= OUTPUT_LIMIT * 2);
    tail.append(&vec![b'b'; OUTPUT_LIMIT + 1]);
    tail.append(b"hidden suffix\nnext\n");
    assert!(tail.complete(true).ends_with(b"latest\nnext\n"));
}

#[cfg(unix)]
#[test]
fn registry_cancel_after_dispatch_is_an_interruption() {
    let mut job = fixture_job(JobState::Running);
    let cancel = Arc::clone(&job.cancel);
    job.wake = Some(Arc::new(move || cancel.store(true, Ordering::Release)));
    let mut command = Command::new("sleep");
    command.arg("30");
    let error = crate::docker::registry::login_process(
        command, zeroize::Zeroizing::new("fixture".into()), &job, Duration::from_secs(2),
    ).unwrap_err();
    assert!(job.live.lock().unwrap().dispatched);
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
}

#[cfg(unix)]
#[test]
fn archive_stdout_bypasses_the_redacted_diagnostic_pipe() {
    let job = fixture_job(JobState::Running);
    let archive = tempfile::NamedTempFile::new().unwrap();
    let mut command = Command::new("sh");
    command.args(["-c", "printf 'archive'; printf 'token=fixture\\ndone\\n' >&2"]);
    let output = capture_job(
        command, Duration::from_secs(2), &job, JobOutput::Redact(Vec::new()), Stdio::null(),
        Some(archive.as_file().try_clone().unwrap().into()),
    ).unwrap();
    assert!(output.status.success());
    assert_eq!(std::fs::read(archive.path()).unwrap(), b"archive");
    assert_eq!(output.stdout, b"[redacted]\ndone\n");
}
