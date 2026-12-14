//! Actual local captures via the transfer path, using disposable fixture commands only.

use super::*;
use crate::remote::TransferDrain;
use std::{process::Command, sync::mpsc, thread};

const LIMIT: Duration = Duration::from_secs(6);

fn wait_for(mut ready: impl FnMut() -> bool, milestone: &str) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < LIMIT, "{milestone}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn mark(dir: &Path, name: &str) {
    std::fs::write(dir.join(name), b"fixture only").unwrap();
}

fn dummy(dir: &Path, label: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command.current_dir(dir).args([
        "-c",
        r#": > "$1-started"
i=0
while [ ! -f "$1-release" ] && [ "$i" -lt 250 ]; do sleep .02; i=$((i+1)); done
[ -f "$1-release" ] || exit 3
printf '42\n'"#,
        "fixture",
        label,
    ]);
    command
}

fn fixture_host() -> SshRemoteHost {
    SshRemoteHost {
        id: "fixture".into(),
        name: "disposable fixture".into(),
        host: "never-connect.invalid".into(),
        port: 22,
        user: "fixture".into(),
        key_path: String::new(),
        password: String::new(),
        credential_ref: None,
        remote_cwd: String::new(),
        use_agent: false,
        strict_host_key: true,
        rdp: None,
        vnc: None,
    }
}

#[test]
fn local_transfer_capture_progress_capture_and_worker_must_all_retire() {
    let dir = tempfile::tempdir().unwrap();
    let worker_dir = dir.path().to_owned();
    let workers = TransferDrain::new();
    let (progress_events, _) = mpsc::channel();
    let (sent, reported) = mpsc::channel();
    let (release, finish_job) = mpsc::channel();
    workers
        .start(move |proof| {
            let cancel = AtomicBool::default();
            let progress = Progress {
                direction: "Uploading",
                name: "fixture".into(),
                next: None,
                completed: 0,
                count: 1,
                bytes: 0,
                total_bytes: Some(42),
                speed: None,
            };
            let result = transfer_with_progress(
                &fixture_host(),
                dummy(&worker_dir, "transfer"),
                &cancel,
                &progress_events,
                &egui::Context::default(),
                progress,
                proof,
                |stop| {
                    let output = thread::scope(|scope| {
                        // Report the existing stop directive without cancelling this dummy;
                        // it must keep the scope alive until released by the fixture.
                        scope.spawn(|| {
                            wait_for(|| stop.load(Ordering::Relaxed), "primary capture returned");
                            mark(&worker_dir, "primary-returned");
                        });
                        ssh_file_transfer_output(
                            None,
                            dummy(&worker_dir, "progress"),
                            LIMIT,
                            None,
                            proof,
                        )
                    })
                    .unwrap();
                    assert!(output.status.success());
                    Some(42)
                },
            );
            sent.send(result).unwrap();
            finish_job.recv_timeout(LIMIT).unwrap();
        })
        .unwrap();

    wait_for(
        || dir.path().join("transfer-started").is_file(),
        "transfer dummy started",
    );
    wait_for(
        || dir.path().join("progress-started").is_file(),
        "progress dummy started",
    );
    assert!(workers.fence());
    assert!(workers.start(|_| panic!("late worker")).is_err());
    assert!(!workers.wait(Duration::from_millis(25)));

    mark(dir.path(), "transfer-release");
    wait_for(
        || dir.path().join("primary-returned").is_file(),
        "main transfer capture returned",
    );
    assert!(!workers.wait(Duration::from_millis(25)));
    assert!(reported.try_recv().is_err());

    mark(dir.path(), "progress-release");
    reported.recv_timeout(LIMIT).unwrap().unwrap();
    assert!(!workers.wait(Duration::from_millis(25)));
    release.send(()).unwrap();
    assert!(workers.wait(Duration::from_secs(2)));
}
