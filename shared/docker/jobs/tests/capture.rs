//! Check credential redaction, bounded job output and process streams.

use super::*;
use crate::docker::jobs::output::Tail;

#[test]
fn live_tail_does_not_publish_an_incomplete_credential_line() {
    let mut tail = Tail::default();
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
fn redaction_handles_invalid_bytes_without_mutating_the_known_secret() {
    let secret = zeroize::Zeroizing::new("fixture".to_owned());
    let output = redact(b"\xff fixture\n", std::slice::from_ref(&secret));
    assert_eq!(output, "� [redacted]\n");
    assert_eq!(secret.as_str(), "fixture");
}

#[test]
fn key_material_stays_hidden_after_the_header_leaves_the_tail() {
    let mut tail = Tail::default();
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
fn discarded_and_control_split_headers_still_hide_key_material() {
    for padding in [0, OUTPUT_LIMIT + 1] {
        let mut tail = Tail::default();
        tail.append(&vec![b'x'; padding]);
        tail.append(b"--\r---BE");
        tail.append(b"GIN PRIVATE KEY--\r---\nmaterial\n");
        assert!(!String::from_utf8_lossy(tail.complete(true)).contains("material"));
        tail.append(b"-----END PRIVATE KEY-----\nready\n");
        assert!(tail.complete(false).ends_with(b"ready\n"));
    }
}

#[test]
fn rendered_tail_keeps_the_latest_complete_records() {
    let log = format!("{}\npassword=fixture\nfailed to pull\n", "☃".repeat(22_000));
    assert_eq!(redact(log.as_bytes(), &[]), "[redacted]\nfailed to pull\n");
    let exact = "a\n".repeat(OUTPUT_LIMIT / 2);
    assert_eq!(redact(format!("old\n{exact}").as_bytes(), &[]), exact);
}

#[test]
fn job_tail_evicts_whole_lines_before_growing() {
    let mut tail = Tail::default();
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
        command, &crate::docker::sudo::Access::Direct, zeroize::Zeroizing::new("fixture".into()), &job, Duration::from_secs(2),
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
        command, Duration::from_secs(2), &job, JobOutput::Redact(Vec::new()), None,
        Some(archive.as_file().try_clone().unwrap().into()),
    ).unwrap();
    assert!(output.status.success());
    assert_eq!(std::fs::read(archive.path()).unwrap(), b"archive");
    assert_eq!(output.stdout, b"[redacted]\ndone\n");
}

#[test]
fn failed_capture_withholds_the_unfinished_record() {
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }
    let job = fixture_job(JobState::Running);
    let reader = b"ready\nprivate fragment".as_slice().chain(Broken);
    let (text, eof) = JobOutput::Redact(Vec::new()).read_tail(reader, &job);
    assert_eq!(text, "ready\nDocker output capture was interrupted.\n");
    assert!(!eof);
}
