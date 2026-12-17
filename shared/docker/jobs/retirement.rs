//! Independent proof for the launcher-owned local queue worker and captures.
//! No Docker operation, cancellation, engine query or signal originates here.

use std::{
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, TryLockError,
    },
    thread::JoinHandle,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LocalJobRetirement {
    Open,
    Waiting,
    Complete,
    Unconfirmed,
}

#[derive(Default)]
pub(super) struct LocalJobs {
    fenced: bool,
    workers: Vec<JoinHandle<()>>,
    pub(super) captures: Arc<Captures>,
}

impl LocalJobs {
    pub(super) fn ensure_admission(&self) -> io::Result<()> {
        if self.fenced {
            Err(io::Error::other("New local Docker jobs are blocked."))
        } else {
            Ok(())
        }
    }

    pub(super) fn fence(&mut self) {
        self.fenced = true;
    }

    pub(super) fn wait_for(&mut self, worker: JoinHandle<()>) {
        self.workers.push(worker);
    }

    pub(super) fn poll(&mut self) -> LocalJobRetirement {
        if !self.fenced {
            return LocalJobRetirement::Open;
        }
        let captures = &self.captures;
        collect_finished(&mut self.workers, |result| {
            if result.is_err() {
                captures.unconfirmed();
            }
        });
        match self.captures.poll() {
            LocalJobRetirement::Complete if !self.workers.is_empty() => LocalJobRetirement::Waiting,
            other => other,
        }
    }
}

#[derive(Default)]
pub(super) struct Captures {
    unconfirmed: AtomicBool,
    readers: Mutex<Vec<JoinHandle<bool>>>,
}

impl Captures {
    pub(super) fn unconfirmed(&self) {
        self.unconfirmed.store(true, Ordering::Release);
    }

    pub(super) fn track(&self, reader: JoinHandle<bool>) {
        if let Ok(mut readers) = self.readers.lock() {
            self.collect(&mut readers);
            readers.push(reader);
        } else {
            self.unconfirmed();
        }
    }

    fn collect(&self, readers: &mut Vec<JoinHandle<bool>>) {
        collect_finished(readers, |result| {
            if !matches!(result, Ok(true)) {
                self.unconfirmed();
            }
        });
    }

    fn poll(&self) -> LocalJobRetirement {
        let mut readers = match self.readers.try_lock() {
            Ok(readers) => readers,
            Err(TryLockError::WouldBlock) => return LocalJobRetirement::Waiting,
            Err(TryLockError::Poisoned(_)) => return LocalJobRetirement::Unconfirmed,
        };
        self.collect(&mut readers);
        if self.unconfirmed.load(Ordering::Acquire) {
            LocalJobRetirement::Unconfirmed
        } else if readers.is_empty() {
            LocalJobRetirement::Complete
        } else {
            LocalJobRetirement::Waiting
        }
    }
}

fn collect_finished<T>(
    workers: &mut Vec<JoinHandle<T>>,
    mut done: impl FnMut(std::thread::Result<T>),
) {
    let mut index = 0;
    while index < workers.len() {
        if workers[index].is_finished() {
            done(workers.swap_remove(index).join());
        } else {
            index += 1;
        }
    }
}
