//! Fixed disposable local child receipts; no arbitrary process is signalled.

use super::*;
use std::process::{Command, Stdio};

fn finished_child() -> ExitStatus {
    Command::new("/bin/true").env_clear().status().unwrap()
}

fn reader(eof: bool) -> Option<JoinHandle<bool>> {
    Some(thread::spawn(move || eof))
}

#[test]
fn pre_registration_fence_reaches_later_owned_child() {
    let drain = ScriptDrain::new();
    let pending = drain.reserve().unwrap();
    assert!(drain.fence_and_request_owned_stop());
    assert!(drain.reserve().is_none());
    assert!(!drain.wait(Duration::ZERO));

    let mut child = Command::new("/bin/sleep")
        .arg("5")
        .env_clear()
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    drain.attach_owned_child(&pending, &child);
    let deadline = Instant::now() + Duration::from_secs(2);
    let status = loop {
        match child.try_wait().unwrap() {
            Some(status) => break status,
            None if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            None => {
                // Clean up the known disposable test child if the platform is unsupported.
                let _ = child.kill();
                let _ = child.wait();
                panic!("the test kernel did not complete the pidfd-requested stop");
            }
        }
    };
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(status.signal(), Some(libc::SIGTERM));
    assert!(!drain.wait(Duration::ZERO)); // OS wait alone is not the receipt.
    pending.finish_pipes_with_cleanup(Some(status), [reader(true), reader(true)], true);
    assert!(drain.wait(Duration::ZERO));
}

#[test]
fn unavailable_stop_authority_never_becomes_a_confirmed_lock_request() {
    let drain = ScriptDrain::new();
    let pending = drain.reserve().unwrap();
    // Model a kernel or policy that cannot supply a pidfd.
    *pending.0.control.lock().unwrap() = StopHandle::Unavailable;
    assert!(drain.fence_and_request_owned_stop());
    pending.finish_pipes_with_cleanup(Some(finished_child()), [reader(true), reader(true)], true);
    assert!(!drain.wait(Duration::ZERO));
}

#[test]
fn ambiguous_reader_or_cleanup_keeps_retirement_unconfirmed_after_exit() {
    for (second_eof, cleaned) in [(false, true), (true, false)] {
        let drain = ScriptDrain::new();
        let pending = drain.reserve().unwrap();
        assert!(drain.fence_and_request_owned_stop());
        pending.finish_pipes_with_cleanup(
            Some(finished_child()),
            [reader(true), reader(second_eof)],
            cleaned,
        );
        assert!(!drain.wait(Duration::ZERO));
    }
}
