// Kept apart from visible rows and existing Stop or ordinary close semantics.
static LOCAL_SCRIPTS: script_drain::ScriptDrain = script_drain::ScriptDrain::new();

#[allow(dead_code)]
pub(crate) fn fence_local_script_shells() -> bool {
    LOCAL_SCRIPTS.fence()
}

#[allow(dead_code)]
pub(crate) fn wait_for_local_script_shells(budget: std::time::Duration) -> bool {
    LOCAL_SCRIPTS.wait(budget)
}

fn remove_local_askpass(dir: std::path::PathBuf) -> bool {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => true,
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

impl ScriptExecution {
    fn begin_run(&mut self) {
        self.stop();
        self.pid = None;
        self.local_child = None;
        // A previous watcher can complete after restart. Give each run its own state.
        self.status = Arc::new(Mutex::new(ScriptRunStatus::Running));
        self.logs = Arc::new(Mutex::new(VecDeque::new()));
        self.cancel_flag = Arc::new(AtomicBool::new(false));
        self.started_at = Some(Instant::now());
    }
}

#[cfg(test)]
#[test]
fn completion_of_previous_script_cannot_replace_new_run_status() {
    let mut execution = ScriptExecution::new("fixture".into());
    execution.begin_run();
    let old_status = Arc::clone(&execution.status);
    let old_cancellation = Arc::clone(&execution.cancel_flag);
    execution.begin_run();
    *old_status.lock().unwrap() = ScriptRunStatus::Success(0);
    assert_eq!(*execution.status.lock().unwrap(), ScriptRunStatus::Running);
    assert!(old_cancellation.load(Ordering::SeqCst));
    assert!(!execution.cancel_flag.load(Ordering::SeqCst));
}

#[cfg(all(test, unix))]
mod local_drain_fixtures {
    use super::*;
    use script_drain::ScriptDrain;
    use std::{path::PathBuf, sync::atomic::AtomicUsize, time::Duration};

    struct FixtureDir(PathBuf);

    impl FixtureDir {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "sl-script-drain-fixture-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for FixtureDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn script(dir: &FixtureDir, body: &str) -> CustomScript {
        CustomScript {
            id: "disposable-fixture".into(),
            name: "disposable-fixture".into(),
            script: body.into(),
            shell: "/bin/sh".into(),
            cwd: dir.0.to_str().unwrap().into(),
            autostart: false,
            host_id: None,
        }
    }

    #[test]
    fn local_shell_exit_and_deleted_row_do_not_complete_open_pipe_readers() {
        let dir = FixtureDir::new();
        let drain = ScriptDrain::new();
        let mut execution = ScriptExecution::new("fixture".into());
        let script = script(
            &dir,
            "(i=0; while [ ! -f release ] && [ \"$i\" -lt 80 ]; do sleep .05; i=$((i+1)); done; \
             printf 'late fixture stdout\\n'; printf 'late fixture stderr\\n' >&2) & exit 0",
        );
        execute_local_script_on(&script, &mut execution, None, &drain);
        let start = Instant::now();
        while *execution.status.lock().unwrap() == ScriptRunStatus::Running
            && start.elapsed() < Duration::from_secs(1)
        {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            *execution.status.lock().unwrap(),
            ScriptRunStatus::Success(0)
        );
        let logs = Arc::clone(&execution.logs);
        drop(execution);
        assert!(drain.fence());
        assert!(!drain.wait(Duration::from_millis(25)));
        std::fs::write(dir.0.join("release"), b"fixture").unwrap();
        assert!(drain.wait(Duration::from_secs(2)));
        let logs = logs.lock().unwrap();
        assert!(logs
            .iter()
            .any(|line| line.text.as_ref() == "late fixture stdout"));
        assert!(logs
            .iter()
            .any(|line| line.text.as_ref() == "late fixture stderr"));
    }

    #[test]
    fn normal_stop_of_a_live_local_child_still_requires_confirmed_wait() {
        let dir = FixtureDir::new();
        let drain = ScriptDrain::new();
        let mut execution = ScriptExecution::new("fixture".into());
        let script = script(&dir, "exec /bin/sleep 5");
        execute_local_script_on(&script, &mut execution, None, &drain);
        assert_eq!(*execution.status.lock().unwrap(), ScriptRunStatus::Running);
        assert!(drain.fence());
        assert!(!drain.wait(Duration::from_millis(25)));
        // The live fixture is this repository-owned child, not a process group.
        execution.stop();
        assert!(execution.cancel_flag.load(Ordering::Acquire));
        assert!(drain.wait(Duration::from_secs(2)));
        assert!(matches!(
            *execution.status.lock().unwrap(),
            ScriptRunStatus::Failed(_)
        ));

        let mut rejected = ScriptExecution::new("fixture".into());
        execute_local_script_on(&script, &mut rejected, None, &drain);
        assert_eq!(*rejected.status.lock().unwrap(), ScriptRunStatus::Idle);
        assert!(rejected.pid.is_none());
    }

    #[test]
    fn failed_local_spawn_does_not_leave_a_child_receipt() {
        let dir = FixtureDir::new();
        let drain = ScriptDrain::new();
        let mut execution = ScriptExecution::new("fixture".into());
        let mut script = script(&dir, "exit 0");
        script.shell = dir.0.join("missing-shell").to_str().unwrap().into();
        execute_local_script_on(&script, &mut execution, None, &drain);
        assert!(matches!(
            *execution.status.lock().unwrap(),
            ScriptRunStatus::Failed(_)
        ));
        assert!(execution.pid.is_none());
        assert!(drain.fence());
        assert!(drain.wait(Duration::ZERO));
    }

    #[test]
    fn cleanup_accepts_absence_but_does_not_treat_other_errors_as_cleanup() {
        let dir = FixtureDir::new();
        assert!(remove_local_askpass(dir.0.join("not-created")));
        let file = dir.0.join("not-a-directory");
        std::fs::write(&file, b"fixture").unwrap();
        assert!(!remove_local_askpass(file));
    }
}
