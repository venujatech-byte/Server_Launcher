//! Actual local JobQueue/capture path with fixed Linux fixtures. No engine is used.
use super::*;

fn local(
    queue: &mut JobQueue,
    command: Command,
    timeout: Duration,
    output: JobOutput,
) -> io::Result<Job> {
    queue.enqueue_prepared(
        (
            JobTarget {
                machine: "This PC".into(),
                endpoint: "synthetic-local".into(),
            },
            Machine::Local,
        ),
        "synthetic local fixture",
        JobDetails::new("Owned fixture".into(), Probe::Engine),
        timeout,
        output,
        None,
        Task::Command(command),
    )
}

fn shell(path: &std::path::Path, body: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command.env_clear().current_dir(path).args(["-c", body]);
    command
}

fn wait_until(mut condition: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(4);
    while !condition() {
        assert!(Instant::now() < until, "disposable fixture did not settle");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn completed_and_cleared_job_does_not_certify_capture_reader() {
    let tmp = tempfile::tempdir().unwrap();
    let mut queue = JobQueue::default();
    let command = shell(
        tmp.path(),
        concat!(
            "printf 'fixture output\\n'; ",
            "(i=0; while [ ! -f release ] && [ \"$i\" -lt 160 ]; do ",
            "/bin/sleep .02; i=$((i+1)); done) & exit 0",
        ),
    );
    let job = local(
        &mut queue,
        command,
        Duration::from_secs(2),
        JobOutput::Redact(vec![]),
    )
    .unwrap();

    wait_until(|| job.state() == JobState::Succeeded);
    assert_eq!(queue.local_runner_retirement(), LocalJobRetirement::Open);
    queue.clear_finished("This PC");
    assert!(queue.records().is_empty());
    queue.fence_local_runner();
    assert_eq!(queue.local_runner_retirement(), LocalJobRetirement::Waiting);
    assert!(local(
        &mut queue,
        Command::new("/bin/true"),
        Duration::from_secs(1),
        JobOutput::Hidden
    )
    .is_err());
    assert!(queue.check_submission(false, true).is_err());
    assert!(queue.check_submission(true, false).is_ok()); // SSH is outside this fence.
    drop(job);
    std::fs::write(tmp.path().join("release"), b"fixture").unwrap();
    wait_until(|| queue.local_runner_retirement() == LocalJobRetirement::Complete);
    queue.fence_local_runner();
    assert_eq!(queue.local_runner_retirement(), LocalJobRetirement::Complete);
}

#[test]
fn published_success_cannot_substitute_for_the_actual_queue_worker_join() {
    let tmp = tempfile::tempdir().unwrap();
    let mut queue = JobQueue::default();
    assert!(queue.untouched());
    let watched = Arc::new(Mutex::new(Weak::<Mutex<Arc<JobSnapshot>>>::new()));
    let watch = watched.clone();
    let (published, seen) = mpsc::sync_channel(1);
    let (release, pending) = mpsc::sync_channel::<()>(1);
    let pending = Mutex::new(pending);
    queue.wake_on_change(move || {
        let current = watch.lock().unwrap().upgrade();
        if current.is_some_and(|snapshot| snapshot.lock().unwrap().state == JobState::Succeeded) {
            published.send(()).unwrap();
            pending
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(3))
                .unwrap();
        }
    });
    assert!(!queue.untouched());
    let job = local(
        &mut queue,
        shell(
            tmp.path(),
            concat!(
                "i=0; while [ ! -f dispatch ] && [ \"$i\" -lt 150 ]; do ",
                "/bin/sleep .02; i=$((i+1)); done; test -f dispatch"
            ),
        ),
        Duration::from_secs(4),
        JobOutput::Hidden,
    )
    .unwrap();
    *watched.lock().unwrap() = Arc::downgrade(&job.data);
    std::fs::write(tmp.path().join("dispatch"), b"fixture").unwrap();
    seen.recv_timeout(Duration::from_secs(3)).unwrap();

    assert_eq!(job.state(), JobState::Succeeded);
    queue.fence_local_runner();
    assert_eq!(queue.local_runner_retirement(), LocalJobRetirement::Waiting);
    release.send(()).unwrap();
    wait_until(|| queue.local_runner_retirement() == LocalJobRetirement::Complete);
}

#[test]
fn timed_out_capture_cannot_become_a_confirmed_local_receipt() {
    let mut queue = JobQueue::default();
    let mut command = Command::new("/bin/sleep");
    command.env_clear().arg("5");
    let job = local(
        &mut queue,
        command,
        Duration::from_millis(15),
        JobOutput::Hidden,
    )
    .unwrap();
    wait_until(|| job.state() == JobState::Unknown);
    queue.clear_finished("This PC");
    queue.fence_local_runner();
    assert_eq!(
        queue.local_runner_retirement(),
        LocalJobRetirement::Unconfirmed
    );
}

#[test]
fn unsupported_preparation_fails_closed_without_changing_normal_submission() {
    let mut queue = JobQueue::default();
    queue.check_submission(false, false).unwrap();
    let job = local(
        &mut queue,
        Command::new("/bin/true"),
        Duration::from_secs(1),
        JobOutput::Hidden,
    )
    .unwrap();
    wait_until(|| job.state() == JobState::Succeeded);
    queue.fence_local_runner();
    assert_eq!(
        queue.local_runner_retirement(),
        LocalJobRetirement::Unconfirmed
    );
    assert!(queue.check_submission(false, false).is_err());
}
