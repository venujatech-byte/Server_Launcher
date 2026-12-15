//! Cold-close accounting for launcher-owned, formerly detached desktop tasks.
//! Only an authenticated protected app installs the registry. Other processes
//! (including viewer/helper processes) keep their ordinary spawn semantics.
//! This proves thread completion, not that a detached program or remote
//! operation the thread launched has stopped.
use std::{
    sync::{Mutex, OnceLock},
    thread::{self, JoinHandle},
};

static PROTECTED: OnceLock<Mutex<Work>> = OnceLock::new();

#[derive(Default)]
struct Work {
    workers: Vec<JoinHandle<bool>>,
    children: usize,
    unconfirmed: bool,
    closed: bool,
}

impl Work {
    fn collect(&mut self) -> bool {
        for worker in self.workers.extract_if(.., |worker| worker.is_finished()) {
            self.unconfirmed |= !matches!(worker.join(), Ok(true));
        }
        !self.unconfirmed && self.children == 0 && self.workers.is_empty()
    }

    fn register(&mut self, start: impl FnOnce() -> JoinHandle<bool>) {
        if !self.closed {
            self.collect();
            self.workers.push(start());
        }
    }

    fn seal_if_idle(&mut self) -> bool {
        if self.collect() {
            self.closed = true;
        }
        self.closed
    }
}

/// One receipt per private RunState, never a PID or log ID: IDs may be
/// reused or all zero when logging is off. Dropping an unfinished run must
/// leave the count outstanding, not certify that its child was reaped.
pub(crate) struct ChildReceipt(Option<&'static Mutex<Work>>);

impl ChildReceipt {
    pub(crate) fn start() -> Self {
        let owner = PROTECTED.get();
        if let Some(owner) = owner {
            let mut work = owner.lock().unwrap_or_else(|e| e.into_inner());
            work.children += 1;
        }
        Self(owner)
    }

    // Called exactly once under Run's existing terminal-state mutex.
    pub(crate) fn finish(&self, reaped: bool) {
        if let Some(owner) = self.0 {
            let mut work = owner.lock().unwrap_or_else(|e| e.into_inner());
            work.children -= 1;
            work.unconfirmed |= !reaped;
        }
    }
}

/// A nested reader may have its own join obligation, already consumed by
/// its worker. A failed join or read must outlive a successful child exit.
pub fn unconfirmed() {
    if let Some(owner) = PROTECTED.get() {
        owner.lock().unwrap_or_else(|e| e.into_inner()).unconfirmed = true;
    }
}

/// Called before the protected LauncherApp constructor starts any workers.
/// A sealed generation cannot be reopened in this process.
pub fn track_protected_session() {
    PROTECTED.get_or_init(Mutex::default);
}

/// For calls that previously discarded their JoinHandle. Take the same
/// admission mutex as the final idle check *before* asking the OS to spawn.
pub fn spawn(task: impl FnOnce() + Send + 'static) {
    spawn_pipe(|| {
        thread::spawn(move || {
            task();
            true
        })
    });
}

/// Readers have an additional obligation: reach EOF without an I/O error.
pub fn spawn_pipe(start: impl FnOnce() -> JoinHandle<bool>) {
    if let Some(work) = PROTECTED.get() {
        work.lock()
            .unwrap_or_else(|e| e.into_inner())
            .register(start);
    } else {
        drop(start());
    }
}

pub fn idle() -> bool {
    PROTECTED
        .get()
        .is_some_and(|work| work.try_lock().is_ok_and(|mut w| w.collect()))
}

/// Never signal or cancel a worker. Call only on a confirmed, irreversible
/// close, after checking the other producer owners and the protected file.
pub fn seal_if_idle() -> bool {
    PROTECTED
        .get()
        .is_some_and(|work| work.try_lock().is_ok_and(|mut w| w.seal_if_idle()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    fn await_finish(work: &Work) {
        let end = Instant::now() + Duration::from_secs(3);
        while work.workers.iter().any(|w| !w.is_finished()) {
            assert!(Instant::now() < end);
            thread::yield_now();
        }
    }

    #[test]
    fn ordinary_process_still_delivers_workers_and_reader_output() {
        assert!(PROTECTED.get().is_none());
        let (tx, rx) = mpsc::channel();
        spawn(move || {
            tx.send(1).unwrap();
            spawn_pipe(|| thread::spawn(move || tx.send(2).is_ok()));
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), 1);
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), 2);
        assert!(!idle() && !seal_if_idle());
        assert!(PROTECTED.get().is_none());
    }

    #[test]
    fn busy_close_does_not_cancel_or_fence_then_idle_close_is_final() {
        let mut work = Work::default();
        let (tx, rx) = mpsc::channel();
        work.register(|| thread::spawn(move || rx.recv().is_ok()));
        assert!(!work.seal_if_idle());
        work.register(|| thread::spawn(|| true));
        assert_eq!(work.workers.len(), 2);
        tx.send(()).unwrap();
        await_finish(&work);
        assert!(work.seal_if_idle());
        work.register(|| panic!("work admitted after close"));
        assert!(work.seal_if_idle());
    }

    #[test]
    fn panic_and_failed_pipe_cannot_certify_close() {
        for panic in [false, true] {
            let mut work = Work::default();
            work.register(|| {
                thread::spawn(move || {
                    assert!(!panic, "synthetic task panic");
                    false
                })
            });
            await_finish(&work);
            assert!(!work.seal_if_idle());
            work.register(|| thread::spawn(|| true));
            await_finish(&work);
            assert!(!work.seal_if_idle());
            assert!(!work.closed);
        }
    }
}
