//! Independent admission/retirement registries for app-owned local children.

use std::{
    process::ExitStatus,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub(super) struct ScriptDrain(Mutex<State>);

struct State {
    accepting: bool,
    pending: Vec<Arc<AtomicBool>>,
}

pub(super) struct Completion(Arc<AtomicBool>);

impl ScriptDrain {
    pub(super) const fn new() -> Self {
        Self(Mutex::new(State {
            accepting: true,
            pending: Vec::new(),
        }))
    }

    pub(super) fn reserve(&self) -> Option<Completion> {
        let mut state = self.0.lock().ok()?;
        if !state.accepting {
            return None;
        }
        state.pending.retain(|done| !done.load(Ordering::Acquire));
        let done = Arc::new(AtomicBool::new(false));
        // Register before handing work to the OS, independently of the UI row.
        state.pending.push(Arc::clone(&done));
        Some(Completion(done))
    }

    pub(super) fn fence(&self) -> bool {
        self.0.try_lock().is_ok_and(|mut state| {
            state.accepting = false;
            true
        })
    }

    pub(super) fn wait(&self, budget: Duration) -> bool {
        let budget = budget.min(Duration::from_secs(4));
        let start = Instant::now();
        loop {
            if let Ok(mut state) = self.0.try_lock() {
                if state.accepting {
                    return false;
                }
                state.pending.retain(|done| !done.load(Ordering::Acquire));
                if state.pending.is_empty() {
                    return true;
                }
            }
            let remaining = budget.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return false;
            }
            thread::sleep(remaining.min(Duration::from_millis(15)));
            if start.elapsed() >= budget {
                return false;
            }
        }
    }
}

impl Completion {
    pub(super) fn spawn_failed(self) {
        self.0.store(true, Ordering::Release);
    }

    #[allow(dead_code)] // The Scripts and Cmds registries include this file separately.
    pub(super) fn finish(
        self,
        exit: Option<ExitStatus>,
        readers: [Option<JoinHandle<()>>; 2],
        cleaned: bool,
    ) {
        self.complete(exit, readers, cleaned, |()| true);
    }

    #[cfg(target_os = "linux")]
    #[allow(dead_code)] // Used by the local Cmds registry, not by Scripts.
    pub(super) fn finish_pipes(
        self,
        exit: Option<ExitStatus>,
        readers: [Option<JoinHandle<bool>>; 2],
    ) {
        self.complete(exit, readers, true, |reached_eof| reached_eof);
    }

    fn complete<T>(
        self,
        exit: Option<ExitStatus>,
        readers: [Option<JoinHandle<T>>; 2],
        cleaned: bool,
        accept: impl Fn(T) -> bool,
    ) {
        let mut complete = cleaned && exit.is_some();
        for reader in readers {
            // Join each known worker even if another failed or never started.
            complete &= reader.is_some_and(|reader| reader.join().is_ok_and(&accept));
        }
        if complete {
            self.0.store(true, Ordering::Release);
        }
        // Dropping a receipt without proof never counts as completion.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admission_is_not_ready_until_the_fence_closes() {
        let scripts = ScriptDrain::new();
        assert!(!scripts.wait(Duration::ZERO));
        assert!(scripts.fence());
        assert!(scripts.reserve().is_none());
        assert!(scripts.wait(Duration::ZERO));
    }

    #[test]
    fn panicked_watcher_does_not_complete_its_dropped_reservation() {
        let scripts = ScriptDrain::new();
        let reserved = scripts.reserve().unwrap();
        let watcher = thread::spawn(move || {
            let _reserved = reserved;
            panic!("synthetic watcher abort");
        });
        assert!(watcher.join().is_err());
        assert!(scripts.fence());
        assert!(!scripts.wait(Duration::ZERO));
    }

    #[test]
    #[cfg(unix)]
    fn exit_and_both_joins_and_cleanup_must_all_be_proven() {
        let exit = std::process::Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .status()
            .unwrap();
        assert!(exit.success());
        for (confirmed_exit, cleaned, has_both, ready) in [
            (None, true, true, false),
            (Some(exit), false, true, false),
            (Some(exit), true, false, false),
            (Some(exit), true, true, true),
        ] {
            let scripts = ScriptDrain::new();
            let completion = scripts.reserve().unwrap();
            assert!(scripts.fence());
            assert!(!scripts.wait(Duration::ZERO));
            completion.finish(
                confirmed_exit,
                [
                    Some(thread::spawn(|| {})),
                    has_both.then(|| thread::spawn(|| {})),
                ],
                cleaned,
            );
            assert_eq!(scripts.wait(Duration::ZERO), ready);
        }
    }

    #[test]
    #[cfg(unix)]
    fn panicked_reader_blocks_even_a_confirmed_exit_and_the_other_reader_joins() {
        let exit = std::process::Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .status()
            .unwrap();
        let scripts = ScriptDrain::new();
        let completion = scripts.reserve().unwrap();
        let failed = thread::spawn(|| panic!("synthetic reader error"));
        let (send, receive) = std::sync::mpsc::channel();
        let joined = thread::spawn(move || send.send(()).unwrap());
        completion.finish(Some(exit), [Some(failed), Some(joined)], true);
        receive.try_recv().unwrap();
        assert!(scripts.fence());
        assert!(!scripts.wait(Duration::ZERO));
    }
}
