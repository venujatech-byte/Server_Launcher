//! Own launcher-side viewer retirement independently of focusable UI rows.

use std::{
    io::{self, BufRead, Read, Write},
    process::{Child, ChildStderr, ChildStdout, ExitStatus},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender, TrySendError},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

const BOOTSTRAP_TIMEOUT: Duration = Duration::from_secs(5);
const CLOSE_GRACE: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(25);
const IDLE_POLL: Duration = Duration::from_millis(500);
const MAX_LINE: usize = 64 * 1024;

// Optional bounded receipt/control polls are owned by the same supervisor
// as the child. The poll receives the actual spawned child PID.
pub(super) type ChildObserver = Box<dyn FnMut(u32) -> io::Result<()> + Send>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ViewerRetirement {
    Open,
    Waiting,
    Complete,
    Unconfirmed,
}

#[derive(Default)]
pub(super) struct OwnedViewers {
    fenced: bool,
    waiting: Vec<JoinHandle<bool>>,
    unconfirmed: bool,
}

pub(super) struct Control {
    focus: SyncSender<()>,
    stop: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    supervisor: thread::Thread,
}

impl Control {
    pub(super) fn focus(&self) -> bool {
        !self.closed() && !matches!(self.focus.try_send(()), Err(TrySendError::Disconnected(())))
    }

    pub(super) fn closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.supervisor.unpark();
    }
}

impl OwnedViewers {
    pub(super) fn ensure_admission(&self) -> io::Result<()> {
        if self.fenced {
            Err(io::Error::other("New remote desktop sessions are blocked."))
        } else {
            Ok(())
        }
    }

    pub(super) fn start(
        &mut self,
        spawn: impl FnOnce() -> io::Result<Child>,
        frame: Option<Zeroizing<Vec<u8>>>,
        output: impl FnOnce(ChildStdout) -> bool + Send + 'static,
        errors: impl FnOnce(ChildStderr) -> bool + Send + 'static,
        notice: impl FnOnce(Option<ExitStatus>, bool) + Send + 'static,
    ) -> io::Result<Control> {
        self.start_observed(spawn, frame, None, output, errors, notice)
    }

    pub(super) fn start_observed(
        &mut self,
        spawn: impl FnOnce() -> io::Result<Child>,
        frame: Option<Zeroizing<Vec<u8>>>,
        observer: Option<ChildObserver>,
        output: impl FnOnce(ChildStdout) -> bool + Send + 'static,
        errors: impl FnOnce(ChildStderr) -> bool + Send + 'static,
        notice: impl FnOnce(Option<ExitStatus>, bool) + Send + 'static,
    ) -> io::Result<Control> {
        self.ensure_admission()?;
        self.collect();
        let mut child = spawn()?;
        let mut input = child.stdin.take().expect("viewer stdin was piped");
        let stdout = child.stdout.take().expect("viewer stdout was piped");
        let stderr = child.stderr.take().expect("viewer stderr was piped");
        let (focus, commands) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let closed = Arc::new(AtomicBool::new(false));
        let ready = Arc::new(AtomicBool::new(false));
        let (pipe_stop, pipe_ready) = (stop.clone(), ready.clone());
        // A stalled bootstrap or focus write must not take the Child owner
        // hostage. The bounded channel coalesces repeated focus requests.
        let input = thread::spawn(move || {
            if frame.is_some_and(|frame| input.write_all(&frame).is_err()) {
                return;
            }
            pipe_ready.store(true, Ordering::Release);
            while !pipe_stop.load(Ordering::Acquire) {
                match commands.recv_timeout(IDLE_POLL) {
                    Ok(()) if input.write_all(b"f").is_err() => break,
                    Ok(()) | Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        let output = thread::spawn(move || output(stdout));
        let errors = thread::spawn(move || errors(stderr));
        let (stop_child, show_closed) = (stop.clone(), closed.clone());
        let worker = thread::spawn(move || {
            let (exit, killed) = supervise(&mut child, &stop_child, &ready, &input, observer);
            show_closed.store(true, Ordering::Release);
            notice(exit, killed);
            // A row may close before its streams do. Join all known workers,
            // and require an actual exit status and both confirmed EOFs.
            exit.is_some()
                & input.join().is_ok()
                & matches!(output.join(), Ok(true))
                & matches!(errors.join(), Ok(true))
        });
        let supervisor = worker.thread().clone();
        self.waiting.push(worker);
        Ok(Control {
            focus,
            stop,
            closed,
            supervisor,
        })
    }

    pub(super) fn collect(&mut self) {
        let mut index = 0;
        while index < self.waiting.len() {
            if self.waiting[index].is_finished() {
                let worker = self.waiting.swap_remove(index);
                self.unconfirmed |= !matches!(worker.join(), Ok(true));
            } else {
                index += 1;
            }
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn idle(&mut self) -> bool {
        self.collect();
        !self.fenced && self.waiting.is_empty() && !self.unconfirmed
    }

    pub(super) fn fence(&mut self) {
        self.fenced = true;
    }

    pub(super) fn poll(&mut self) -> ViewerRetirement {
        self.collect();
        if !self.fenced {
            ViewerRetirement::Open
        } else if self.unconfirmed {
            ViewerRetirement::Unconfirmed
        } else if self.waiting.is_empty() {
            ViewerRetirement::Complete
        } else {
            ViewerRetirement::Waiting
        }
    }
}

fn supervise(
    child: &mut Child,
    stop: &AtomicBool,
    ready: &AtomicBool,
    input: &JoinHandle<()>,
    mut observer: Option<ChildObserver>,
) -> (Option<ExitStatus>, bool) {
    let bootstrap_limit = Instant::now() + BOOTSTRAP_TIMEOUT;
    while !stop.load(Ordering::Acquire)
        && !input.is_finished()
        && (ready.load(Ordering::Acquire) || Instant::now() < bootstrap_limit)
    {
        match child.try_wait() {
            Ok(Some(exit)) => {
                stop.store(true, Ordering::Release);
                return (Some(exit), false);
            }
            Ok(None) => {
                if let Some(tick) = &mut observer {
                    if tick(child.id()).is_err() {
                        break;
                    }
                    thread::park_timeout(POLL);
                } else {
                    thread::park_timeout(IDLE_POLL);
                }
            }
            Err(_) => break,
        }
    }
    // Closing a row requests stdin EOF; the supervisor still owns the Child
    // while waiting for a graceful close or killing the same local process.
    stop.store(true, Ordering::Release);
    // Revoke the extra control descriptor before waiting for graceful exit.
    drop(observer);
    let close_limit = Instant::now() + CLOSE_GRACE;
    loop {
        match child.try_wait() {
            Ok(Some(exit)) => return (Some(exit), false),
            Ok(None) if Instant::now() < close_limit => thread::sleep(POLL),
            _ => break,
        }
    }
    let killed = child.kill().is_ok();
    (child.wait().ok(), killed)
}

/// Bound per-line memory and report true only when the underlying stream
/// actually reaches EOF. Truncated lines cannot become control commands.
pub(super) fn read_output(mut reader: impl BufRead, mut line: impl FnMut(&str)) -> bool {
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        let mut fragment = (&mut reader).take((MAX_LINE + 1) as u64);
        match fragment.read_until(b'\n', &mut bytes) {
            Err(_) => return false,
            Ok(0) => return true,
            Ok(_) if bytes.len() > MAX_LINE => {
                if !bytes.ends_with(b"\n") && reader.skip_until(b'\n').is_err() {
                    return false;
                }
                line("[viewer output line exceeded 64 KiB]");
            }
            Ok(_) => {
                if bytes.last() == Some(&b'\n') {
                    bytes.pop();
                    if bytes.last() == Some(&b'\r') {
                        bytes.pop();
                    }
                }
                if let Ok(text) = std::str::from_utf8(&bytes) {
                    line(text);
                }
            }
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "owned_fixtures.rs"]
mod tests;
