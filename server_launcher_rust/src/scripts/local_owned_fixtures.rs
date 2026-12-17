//! Actual Linux-edition shell producer only (not the Windows edition on a Linux check host).

use super::{
    local_drain_fixtures::{script, FixtureDir},
    *,
};
use crate::script_drain::ScriptDrain;
use std::time::Duration;

#[test]
fn dormant_fence_retires_the_actual_local_script_after_its_row_is_dropped() {
    let dir = FixtureDir::new();
    let drain = ScriptDrain::new();
    let mut execution = ScriptExecution::new("fixture".into());
    let script = script(&dir, "exec /bin/sleep 5");
    execute_local_script_on(&script, &mut execution, None, &drain);
    assert_eq!(*execution.status.lock().unwrap(), ScriptRunStatus::Running);
    drop(execution);
    assert!(drain.fence_and_request_owned_stop());
    assert!(drain.reserve().is_none());
    assert!(drain.wait(Duration::from_secs(2)));
}

#[test]
fn a_live_child_that_ignores_graceful_stop_is_not_retired() {
    let dir = FixtureDir::new();
    let drain = ScriptDrain::new();
    let mut execution = ScriptExecution::new("fixture".into());
    let script = script(
        &dir,
        concat!(
            "trap '' TERM; : > ready; ",
            r#"i=0; while [ ! -f release ] && [ "$i" -lt 100 ]; "#,
            "do /bin/sleep .025; i=$((i+1)); done"
        ),
    );
    execute_local_script_on(&script, &mut execution, None, &drain);
    let deadline = Instant::now() + Duration::from_secs(2);
    while !dir.0.join("ready").exists() {
        assert!(Instant::now() < deadline, "synthetic child did not start");
        thread::sleep(Duration::from_millis(5));
    }
    assert!(drain.fence_and_request_owned_stop());
    assert!(!drain.wait(Duration::from_millis(45)));
    assert_eq!(*execution.status.lock().unwrap(), ScriptRunStatus::Running);
    // Tell this disposable child to finish normally; no forced signal.
    std::fs::write(dir.0.join("release"), b"fixture").unwrap();
    assert!(drain.wait(Duration::from_secs(2)));
}
