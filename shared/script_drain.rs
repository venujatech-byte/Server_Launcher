//! Admission and completion for local Scripts shells, not SSH or detached workloads.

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

    pub(super) fn finish(
        self,
        exit: Option<ExitStatus>,
        readers: [Option<JoinHandle<()>>; 2],
        cleaned: bool,
    ) {
        let mut complete = cleaned && exit.is_some();
        for reader in readers {
            // Join each known worker even if another failed or never started.
            complete &= reader.is_some_and(|reader| reader.join().is_ok());
        }
        if complete {
            self.0.store(true, Ordering::Release);
        }
        // Dropping a receipt without proof never counts as completion.
    }
}
