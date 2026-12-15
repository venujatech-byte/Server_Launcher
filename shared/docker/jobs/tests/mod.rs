//! Regression tests for job dispatch, cancellation and history.

use super::*;
mod capture;

fn fixture_job(state: JobState) -> Job {
    Job::from_snapshot(JobSnapshot {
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
    }, Arc::default(), None)
}

#[test]
fn lifecycle_notices_never_include_user_values() {
    let mut snapshot = fixture_job(JobState::Queued).snapshot();
    snapshot.operation = "private-command".into();
    snapshot.details.label = "private-label".into();
    snapshot.target.endpoint = "private-endpoint".into();
    snapshot.output = "private-output".into();
    for (state, expected) in [
        (JobState::Queued, Level::Info),
        (JobState::Running, Level::Info),
        (JobState::Succeeded, Level::Info),
        (JobState::Failed, Level::Error),
        (JobState::Canceled, Level::Warn),
        (JobState::Unknown, Level::Warn),
    ] {
        snapshot.state = state;
        let (level, text) = snapshot.log_notice();
        assert_eq!(level, expected);
        assert_eq!(text, format!("Docker job #0 (operation): {}", state.label("Unknown")));
    }
    snapshot.operation = "build".into();
    assert_eq!(snapshot.log_notice().1, "Docker job #0 (build): Unknown");
}

#[test]
fn cancel_queued_job_records_a_terminal_state() {
    let job = fixture_job(JobState::Queued);
    let mut target = job.snapshot().target;
    assert_eq!(job.state_on(&target), Some(JobState::Queued));
    target.endpoint.push_str("-other");
    assert_eq!(job.state_on(&target), None);
    let queued = job.shared_snapshot();
    assert!(Arc::ptr_eq(&queued, &job.shared_snapshot()));
    job.cancel();
    assert_eq!(queued.state, JobState::Queued);
    assert_eq!(job.shared_snapshot().state, JobState::Canceled);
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
    let running = queue.submit_checked(JobEngine::Local(&engine), "version", &[], Duration::from_secs(1),
        JobOutput::Hidden, Some(Box::new(move |cancel| {
            entered.send(false).unwrap();
            let _ = wait.recv();
            entered.send(cancel.load(Ordering::Acquire)).unwrap();
            Err("Fixture stopped before dispatch".into())
        }))).unwrap();
    assert_eq!(running.log_machine, Some(Machine::Local));
    busy.recv_timeout(Duration::from_secs(2)).unwrap();
    let local = crate::docker::Engine::Local(engine.clone());
    let create = queue.submit_create(
        &local, vec!["create".into(), "--name".into(), "fixture".into()],
        zeroize::Zeroizing::new("KEY=fixture\n".into()),
    ).unwrap();
    let snapshot = create.snapshot();
    create.cancel();
    assert_eq!(snapshot.target, local.job_target());
    assert_eq!(snapshot.operation, "create");
    assert_eq!(snapshot.details.probe, Probe::ContainerName("fixture".into()));
    let mut submit = || queue.submit_checked(JobEngine::Local(&engine), "version", &[],
        Duration::from_secs(1), JobOutput::Hidden,
        Some(Box::new(|_| Err("Fixture stopped before dispatch".into()))));
    let wakes_before_enqueue = wakes.load(Ordering::Relaxed);
    let jobs = (0..16).map(|_| submit().unwrap()).collect::<Vec<_>>();
    assert_eq!(wakes.load(Ordering::Relaxed), wakes_before_enqueue + 16);
    assert!(submit().is_err());
    jobs[0].cancel();
    assert!(submit().is_ok());
    running.cancel();
    drop(release);
    assert!(busy.recv_timeout(Duration::from_secs(2)).unwrap());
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
fn json_history_restores_jobs_without_resuming_them() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("docker-jobs.json");
    let (store, _) = history::History::open(&path, &Arc::default()).unwrap();
    let failed = fixture_job(JobState::Failed);
    {
        let mut guard = failed.data.lock().unwrap();
        let data = Arc::make_mut(&mut guard);
        data.id = 5;
        data.output = "Operation failed\nPassword: fixture-secret".into();
    }
    let running = fixture_job(JobState::Running);
    Arc::make_mut(&mut running.data.lock().unwrap()).id = 6;
    let queued = fixture_job(JobState::Queued);
    Arc::make_mut(&mut queued.data.lock().unwrap()).id = 7;
    let other_pc = fixture_job(JobState::Succeeded);
    {
        let mut guard = other_pc.data.lock().unwrap();
        let data = Arc::make_mut(&mut guard);
        data.id = 8;
        data.target.machine = "fixture@host:22".into();
    }
    for job in [failed, running, queued, other_pc] {
        store.record(&job);
    }
    assert!(store.error().is_none());
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(!saved.contains("fixture-secret"));
    let entries: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(entries[0]["target"]["machine"], "This PC");
    assert_eq!(entries[0]["operation"], "stop");
    assert!(entries[0].get("history_key").is_none());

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
    Arc::make_mut(&mut next.data.lock().unwrap()).queued_at = prior.snapshot().queued_at + Duration::from_secs(1);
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
    queue.record_engine_restart(machine.into(), Some("host-id"), SystemTime::now(), Ok("Service restarted."));
    queue.record_engine_restart(machine.into(), Some("host-id"), SystemTime::now(), Err("Service unavailable."));
    assert!(queue.history_error().is_none());
    assert!(queue.records().iter().all(|job| job.log_machine == Some(Machine::Remote("host-id".into()))));
    drop(queue);

    assert!(!std::fs::read_to_string(&path).unwrap().contains("host-id"));
    let queue = JobQueue::with_history(&path);
    let records = queue.records();
    assert!(records.iter().all(|job| job.log_machine.is_none()));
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
    Arc::make_mut(&mut latest.data.lock().unwrap()).id = 1;
    let released = Arc::downgrade(&latest.data);
    let other = fixture_job(JobState::Succeeded);
    Arc::make_mut(&mut other.data.lock().unwrap()).target.endpoint = "other".into();
    let second = other.snapshot().target;
    actions.push(older.clone());
    actions.push(latest);
    actions.push(other);

    let update = actions.poll(&target);
    assert!(update.busy && update.changed);
    assert_eq!(update.latest.unwrap().state, JobState::Canceled);
    assert!(released.upgrade().is_none());
    assert!(!actions.poll(&target).changed);
    Arc::make_mut(&mut older.data.lock().unwrap()).state = JobState::Succeeded;
    let update = actions.poll(&target);
    assert!(update.changed && !update.busy);
    assert_eq!(update.latest.unwrap().state, JobState::Canceled);
    assert!(actions.poll(&second).changed);
    assert!(!actions.poll(&second).changed);
}

#[test]
fn late_worker_save_cannot_restore_a_cleared_job() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("docker-jobs.json");
    let (store, _) = history::History::open(&path, &Arc::default()).unwrap();
    let job = fixture_job(JobState::Succeeded);
    let worker = job.clone();
    store.record(&job);
    store.remove(&[job]);
    store.record(&worker);
    assert!(store.error().is_none());
    let (_, restored) = history::History::open(&path, &Arc::default()).unwrap();
    assert!(restored.is_empty());
}

#[cfg(target_os = "linux")]
mod retirement;
