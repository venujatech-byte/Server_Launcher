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
