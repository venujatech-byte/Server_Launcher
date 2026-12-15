//! This integration test owns its protected-process registry. No logging,
//! user profile, remote service, PID lookup or signal is required.
#![cfg(target_os = "linux")]

use launcher_core::{
    launcher_logs::{Run, Source},
    runtime_work,
};
use std::process::Command;

#[test]
fn only_the_matching_private_run_may_release_its_child() {
    let new_run = || Run::new(&Command::new("/bin/true"), Source::Launcher, None);
    let mut child = Command::new("/bin/true").env_clear().spawn().unwrap();
    let pid = child.id();
    let status = child.wait().unwrap();
    let ordinary = new_run();
    ordinary.started(pid);
    runtime_work::track_protected_session();
    ordinary.finish(Some(status), false);
    assert!(runtime_work::idle());

    let failed_spawn = new_run();
    failed_spawn.finish(None, false);
    assert!(runtime_work::idle());

    let first = new_run();
    let second = new_run();
    first.started(pid);
    first.started(pid);
    second.started(pid);
    assert!(!runtime_work::seal_if_idle());
    first.finish(Some(status), false);
    first.clone().finish(Some(status), false);
    assert!(!runtime_work::idle());
    second.finish(Some(status), false);
    assert!(runtime_work::idle());

    let lost = new_run();
    lost.started(pid);
    lost.finish(None, false);
    lost.finish(Some(status), false);
    let later = new_run();
    later.started(pid);
    later.finish(Some(status), false);
    assert!(!runtime_work::seal_if_idle());
}
