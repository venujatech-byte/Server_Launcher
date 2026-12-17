//! Explicit local Cmds shell/reader tests; no SSH or detached application is invoked.

use super::*;
use std::{
    io::{self, Read},
    time::{Duration, Instant},
};

fn shell(dir: &Path) -> TerminalSession {
    TerminalSession {
        cwd: dir.to_path_buf(),
        ..TerminalSession::default()
    }
}

#[test]
fn local_shell_exit_and_dropped_panel_do_not_complete_inherited_pipes() {
    let dir = tempfile::tempdir().unwrap();
    let drain = local_child_drain::ScriptDrain::new();
    let mut term = shell(dir.path());
    term.execute_local_on(
        "(i=0; while [ ! -f release ] && [ \"$i\" -lt 80 ]; do sleep .05; i=$((i+1)); done; \
         printf 'late stdout'; printf 'late stderr' >&2) & exit 0",
        "",
        &drain,
    );
    let start = Instant::now();
    while term.is_running() && start.elapsed() < Duration::from_secs(1) {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        *term.status.lock().unwrap(),
        TerminalCommandStatus::Success(0)
    );
    let logs = Arc::clone(&term.logs);
    drop(term);
    assert!(drain.fence());
    assert!(!drain.wait(Duration::from_millis(25)));
    std::fs::write(dir.path().join("release"), b"fixture only").unwrap();
    assert!(drain.wait(Duration::from_secs(2)));
    let logs = logs.lock().unwrap();
    assert!(logs
        .iter()
        .any(|line| line.text.as_ref() == "late stdout" && line.kind == LogKind::Stdout));
    assert!(logs
        .iter()
        .any(|line| line.text.as_ref() == "late stderr" && line.kind == LogKind::Stderr));
}

#[test]
fn existing_ctrl_c_stops_the_live_fixture_and_drain_needs_its_exit() {
    let dir = tempfile::tempdir().unwrap();
    let drain = local_child_drain::ScriptDrain::new();
    let mut term = shell(dir.path());
    term.execute_local_on("exec /bin/sleep 5", "", &drain);
    assert!(term.is_running());
    assert!(drain.fence());
    assert!(!drain.wait(Duration::from_millis(25)));
    // Only the live synthetic child is interrupted; nothing outside this fixture.
    term.interrupt();
    assert!(term.running_child.is_none());
    assert!(drain.wait(Duration::from_secs(2)));
    assert!(term
        .logs
        .lock()
        .unwrap()
        .iter()
        .any(|entry| entry.text.as_ref() == "^C"));

    let mut late = shell(dir.path());
    late.execute_local_on("printf 'must not spawn'", "", &drain);
    assert!(late.running_child.is_none());
    assert!(!late.is_running());
}

#[test]
fn failed_spawn_resolves_without_asserting_wait_or_reader_success() {
    let dir = tempfile::tempdir().unwrap();
    let drain = local_child_drain::ScriptDrain::new();
    let mut term = shell(dir.path());
    let missing_working_dir = dir.path().join("does-not-exist");
    term.execute_local_on("exit 0", missing_working_dir.to_str().unwrap(), &drain);
    assert!(matches!(
        *term.status.lock().unwrap(),
        TerminalCommandStatus::Failed(_)
    ));
    assert!(term.running_child.is_none());
    assert!(drain.fence());
    assert!(drain.wait(Duration::ZERO));
}

#[test]
fn actual_logged_read_failure_does_not_certify_retirement() {
    struct FailedPipe;
    impl Read for FailedPipe {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("synthetic pipe read error"))
        }
    }

    let cmd = &mut Command::new("/bin/sh");
    cmd.args(["-c", "exit 0"]);
    let run = Run::new(cmd, Source::Launcher, None);
    let exit = cmd.status().unwrap();
    let logs = Arc::default();
    let failed = crate::service::spawn_joinable_logged_stream_reader(
        FailedPipe,
        Arc::clone(&logs),
        10,
        LogKind::Stdout,
        None,
        run.clone(),
    );
    let reached_eof = crate::service::spawn_joinable_logged_stream_reader(
        io::Cursor::new(b"fixture output"),
        logs,
        10,
        LogKind::Stderr,
        None,
        run,
    );
    let drain = local_child_drain::ScriptDrain::new();
    let completion = drain.reserve().unwrap();
    completion.finish_pipes(Some(exit), [Some(failed), Some(reached_eof)]);
    assert!(drain.fence());
    assert!(!drain.wait(Duration::ZERO));
}

#[test]
fn dormant_stop_retires_only_the_owned_embedded_child_after_row_removal() {
    let dir = tempfile::tempdir().unwrap();
    let drain = local_child_drain::ScriptDrain::new();
    let mut term = shell(dir.path());
    term.execute_local_on("exec /bin/sleep 5", "", &drain);
    assert!(term.is_running());
    assert!(term.running_child.is_some());
    drop(term);

    assert!(drain.fence_and_request_owned_stop());
    assert!(drain.reserve().is_none());
    assert!(drain.wait(Duration::from_secs(2)));
}

#[test]
fn completed_builtin_has_no_child_and_a_closed_gate_preserves_terminal_input() {
    let dir = tempfile::tempdir().unwrap();
    let drain = local_child_drain::ScriptDrain::new();
    let mut term = shell(dir.path());
    term.execute_local_on("pwd", "", &drain);
    assert_eq!(term.history, ["pwd"]);
    assert!(term.running_child.is_none());
    assert!(drain.fence_and_request_owned_stop());
    assert!(drain.wait(Duration::ZERO));

    let previous_log_count = term.logs.lock().unwrap().len();
    term.input_text = "unsubmitted fixture input".into();
    term.execute_local_on("history", "", &drain);
    term.execute_local_on("printf 'must not launch'", "", &drain);
    assert_eq!(term.history, ["pwd"]);
    assert_eq!(term.logs.lock().unwrap().len(), previous_log_count);
    assert_eq!(term.input_text, "unsubmitted fixture input");
    assert!(term.running_child.is_none());
    assert!(!term.is_running());
}
