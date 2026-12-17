//! Exact parent viewer ownership path with fixed local processes, no viewer or host.
use super::*;
use std::{
    io::{BufReader, Cursor},
    os::fd::AsRawFd,
    process::{Command, Stdio},
};

fn spawn(program: &str, args: &[&str]) -> io::Result<Child> {
    Command::new(program)
        .args(args)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

fn drain(mut reader: impl Read) -> bool {
    io::copy(&mut reader, &mut io::sink()).is_ok()
}

fn poll_until(viewers: &mut OwnedViewers, target: ViewerRetirement) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let seen = viewers.poll();
        if seen == target {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "awaiting {target:?}, got {seen:?}"
        );
        thread::sleep(POLL);
    }
}

#[test]
fn natural_exit_and_dropped_row_do_not_bypass_parent_reader_receipts() {
    let mut viewers = OwnedViewers::default();
    let (reported, exit) = mpsc::channel();
    let (release, hold_reader) = mpsc::channel();
    let row = viewers
        .start(
            || spawn("/bin/true", &[]),
            None,
            move |stdout| drain(stdout) && hold_reader.recv_timeout(Duration::from_secs(3)).is_ok(),
            drain,
            move |status, killed| reported.send((status, killed)).unwrap(),
        )
        .unwrap();
    let (status, killed) = exit.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(status.unwrap().success());
    assert!(!killed);
    assert!(row.closed());
    drop(row);
    assert!(!viewers.idle());
    assert!(viewers.ensure_admission().is_ok());
    assert_eq!(viewers.poll(), ViewerRetirement::Open);

    viewers.fence();
    assert_eq!(viewers.poll(), ViewerRetirement::Waiting);
    assert!(viewers
        .start(
            || panic!("fenced viewer must not spawn"),
            None,
            drain,
            drain,
            |_, _| {}
        )
        .is_err());
    release.send(()).unwrap();
    poll_until(&mut viewers, ViewerRetirement::Complete);
}

#[test]
fn normal_focus_follows_bootstrap_and_row_close_requests_graceful_child_eof() {
    let mut viewers = OwnedViewers::default();
    let (reported, exit) = mpsc::channel();
    let (seen, output) = mpsc::channel();
    let row = viewers
        .start(
            || spawn("/bin/cat", &[]),
            Some(Zeroizing::new(b"fixture".to_vec())),
            move |mut stdout| {
                let mut bytes = [0; 8];
                stdout.read_exact(&mut bytes).is_ok() && seen.send(bytes).is_ok() && drain(stdout)
            },
            drain,
            move |status, killed| reported.send((status, killed)).unwrap(),
        )
        .unwrap();
    assert!(row.focus());
    assert_eq!(
        output.recv_timeout(Duration::from_secs(1)).unwrap(),
        *b"fixturef"
    );
    viewers.fence();
    drop(row);
    let (status, killed) = exit.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(status.unwrap().success());
    assert!(!killed);
    poll_until(&mut viewers, ViewerRetirement::Complete);
}

#[test]
fn blocked_fixture_pipe_needs_real_owned_child_exit_before_retirement() {
    let mut viewers = OwnedViewers::default();
    let (reported, exit) = mpsc::channel();
    let row = viewers
        .start(
            || {
                let child = spawn("/bin/sleep", &["20"])?;
                let input = child.stdin.as_ref().unwrap();
                // SAFETY: adjust capacity of this test-owned writable pipe only.
                let capacity = unsafe { libc::fcntl(input.as_raw_fd(), libc::F_SETPIPE_SZ, 4096) };
                assert_eq!(capacity, 4096);
                Ok(child)
            },
            Some(Zeroizing::new(vec![b'x'; 8192])),
            drain,
            drain,
            move |status, killed| reported.send((status, killed)).unwrap(),
        )
        .unwrap();
    viewers.fence();
    thread::sleep(Duration::from_millis(40));
    assert!(!row.closed());
    drop(row);
    assert_eq!(viewers.poll(), ViewerRetirement::Waiting);
    let (status, killed) = exit.recv_timeout(Duration::from_secs(4)).unwrap();
    assert!(status.is_some(), "owned child was not reaped");
    assert!(killed);
    poll_until(&mut viewers, ViewerRetirement::Complete);
}

#[test]
fn ambiguous_reader_never_turns_into_a_retirement_receipt() {
    let mut viewers = OwnedViewers::default();
    let row = viewers
        .start(
            || spawn("/bin/true", &[]),
            None,
            |stdout| {
                assert!(drain(stdout));
                false
            },
            drain,
            |_, _| {},
        )
        .unwrap();
    viewers.fence();
    drop(row);
    poll_until(&mut viewers, ViewerRetirement::Unconfirmed);
    assert_eq!(viewers.poll(), ViewerRetirement::Unconfirmed);
}

#[test]
fn stdout_reader_bounds_lines_and_distinguishes_eof_from_read_error() {
    let mut input = vec![b'x'; MAX_LINE + 3];
    input.extend_from_slice(b"\nnext\r\nlast");
    let mut events = Vec::new();
    assert!(read_output(Cursor::new(input), |line| events.push(line.to_owned())));
    assert_eq!(
        events,
        ["[viewer output line exceeded 64 KiB]", "next", "last"]
    );

    struct FailedRead;
    impl Read for FailedRead {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("synthetic stream failure"))
        }
    }
    assert!(!read_output(BufReader::new(FailedRead), |_| panic!(
        "unexpected line"
    )));
}
