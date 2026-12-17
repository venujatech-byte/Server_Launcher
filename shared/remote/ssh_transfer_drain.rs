//! Admission and retirement for owned file data transfers and local captures.

use std::{
    io,
    process::ExitStatus,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub(crate) static FILE_TRANSFERS: TransferDrain = TransferDrain::new();

pub(crate) struct TransferDrain(Mutex<State>);

struct State {
    accepting: bool,
    workers: Vec<JoinHandle<bool>>,
    unconfirmed: bool,
}

#[derive(Default)]
pub(crate) struct TransferCapture(AtomicUsize);

impl TransferCapture {
    pub(super) fn spawned(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn reaped(&self, status: Option<ExitStatus>) {
        if status.is_some() {
            self.0.fetch_sub(1, Ordering::Relaxed);
        }
    }

    fn complete(&self) -> bool {
        self.0.load(Ordering::Relaxed) == 0
    }
}

impl State {
    fn collect_completed(&mut self) {
        let mut index = 0;
        while index < self.workers.len() {
            if self.workers[index].is_finished() {
                let worker = self.workers.swap_remove(index);
                self.unconfirmed |= !matches!(worker.join(), Ok(true));
            } else {
                index += 1;
            }
        }
    }
}

impl TransferDrain {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(State {
            accepting: true,
            workers: Vec::new(),
            unconfirmed: false,
        }))
    }

    pub(crate) fn start(
        &self,
        task: impl FnOnce(&TransferCapture) + Send + 'static,
    ) -> io::Result<()> {
        let mut state = self
            .0
            .lock()
            .map_err(|_| io::Error::other("SSH file transfer completion is unverified."))?;
        if !state.accepting {
            return Err(io::Error::other("SSH file transfer admissions are closed."));
        }
        state.collect_completed();
        let worker = thread::Builder::new()
            .name("SSH file transfer".into())
            .spawn(move || {
                let proof = TransferCapture::default();
                task(&proof);
                proof.complete()
            })?;
        // Keep the real join handle, independent of a window or a completion event.
        state.workers.push(worker);
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn idle(&self) -> bool {
        self.0.try_lock().is_ok_and(|mut state| {
            state.collect_completed();
            state.accepting && state.workers.is_empty() && !state.unconfirmed
        })
    }

    #[allow(dead_code)]
    pub(crate) fn fence(&self) -> bool {
        self.0.try_lock().is_ok_and(|mut state| {
            state.accepting = false;
            true
        })
    }

    #[allow(dead_code)]
    pub(crate) fn wait(&self, budget: Duration) -> bool {
        let start = Instant::now();
        let budget = budget.min(Duration::from_secs(4));
        loop {
            if let Ok(mut state) = self.0.try_lock() {
                if state.accepting {
                    return false;
                }
                state.collect_completed();
                if state.unconfirmed {
                    return false;
                }
                if state.workers.is_empty() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[cfg(target_os = "linux")]
    #[test]
    fn passive_transfer_probe_preserves_admission_and_waits_for_real_join() {
        let workers = TransferDrain::new();
        let (release, wait) = mpsc::channel();
        assert!(workers.idle());
        workers.start(move |_| wait.recv_timeout(Duration::from_secs(2)).unwrap()).unwrap();
        assert!(!workers.idle());
        workers.start(|_| {}).unwrap();
        release.send(()).unwrap();
        let end = Instant::now() + Duration::from_secs(2);
        while !workers.idle() {
            assert!(Instant::now() < end);
            thread::yield_now();
        }
        assert!(workers.fence() && !workers.idle() && workers.wait(Duration::ZERO));
    }

    #[test]
    fn missing_os_exit_keeps_a_joined_worker_unconfirmed() {
        let workers = TransferDrain::new();
        let (sent, entered) = mpsc::channel();
        workers
            .start(move |proof| {
                proof.spawned();
                proof.reaped(None);
                sent.send(()).unwrap();
            })
            .unwrap();
        entered.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(workers.fence());
        assert!(!workers.wait(Duration::from_millis(100)));
        assert!(workers.0.lock().unwrap().unconfirmed);
    }

    #[test]
    fn a_worker_panic_cannot_certify_completion() {
        let workers = TransferDrain::new();
        let (sent, entered) = mpsc::channel();
        workers
            .start(move |_| {
                sent.send(()).unwrap();
                panic!("synthetic transfer worker error");
            })
            .unwrap();
        entered.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(workers.fence());
        assert!(!workers.wait(Duration::from_millis(100)));
        assert!(workers.0.lock().unwrap().unconfirmed);
    }

    #[test]
    fn open_tracker_is_not_a_drained_tracker() {
        let workers = TransferDrain::new();
        assert!(!workers.wait(Duration::ZERO));
        assert!(workers.fence());
        assert!(workers.wait(Duration::ZERO));
    }
}
