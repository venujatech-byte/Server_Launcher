//! Linux disposable lock coordinator. No ordinary app producers are routed here.
use crate::{
    app::storage_backup::cold_startup::{ColdStartup, ColdStartupBlock, ProtectedStartup},
    remote::{TransferCapture, TransferDrain},
    script_drain::ScriptDrain,
};
use launcher_core::vault::profile::ConfigRoot;
use std::{
    io,
    process::{ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

const DRAIN_BUDGET: Duration = Duration::from_secs(4);

pub(crate) struct Workers {
    script: ScriptDrain,
    terminal: ScriptDrain,
    transfer: TransferDrain,
    inputs: Vec<ChildStdin>,
    cancelled: Arc<AtomicBool>,
}

impl Workers {
    fn new() -> Self {
        Self {
            script: ScriptDrain::new(),
            terminal: ScriptDrain::new(),
            transfer: TransferDrain::new(),
            inputs: Vec::new(),
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(crate) fn start_shells(&mut self) -> io::Result<()> {
        // Only the fixed lab helpers: stdin EOF, no PID-based signal or command
        // taken from settings. Both hold the existing exit/pipe receipts.
        self.inputs.push(spawn_pipe_fixture(&self.script)?);
        self.inputs.push(spawn_pipe_fixture(&self.terminal)?);
        Ok(())
    }

    pub(crate) fn start_transfer(
        &self,
        task: impl FnOnce(&AtomicBool, &TransferCapture) + Send + 'static,
    ) -> io::Result<()> {
        let cancelled = self.cancelled.clone();
        self.transfer
            .start(move |receipt| task(&cancelled, receipt))
    }

    fn fence(&self) -> bool {
        // Attempt every independent fence even if one mutex is busy.
        self.script.fence() & self.terminal.fence() & self.transfer.fence()
    }

    fn request_stop(&mut self) {
        self.inputs.clear(); // Only owned stdin ends.
        self.cancelled.store(true, Ordering::Release);
    }

    fn settled(&self) -> bool {
        self.script.wait(Duration::ZERO)
            & self.terminal.wait(Duration::ZERO)
            & self.transfer.wait(Duration::ZERO)
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        // Window/process exit is not a proof, but release the local fixtures.
        self.request_stop();
    }
}

fn spawn_pipe_fixture(drain: &ScriptDrain) -> io::Result<ChildStdin> {
    let receipt = drain
        .reserve()
        .ok_or_else(|| io::Error::other("Synthetic shell admission is closed."))?;
    let mut child = match Command::new("/bin/cat")
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            receipt.spawn_failed();
            return Err(error);
        }
    };
    let input = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("Missing fixture pipe."))?;
    let output = child.stdout.take().map(read_pipe);
    let errors = child.stderr.take().map(read_pipe);
    thread::spawn(move || receipt.finish_pipes(child.wait().ok(), [output, errors]));
    Ok(input)
}

fn read_pipe(mut pipe: impl io::Read + Send + 'static) -> thread::JoinHandle<bool> {
    thread::spawn(move || io::copy(&mut pipe, &mut io::sink()).is_ok())
}

struct Live {
    _settings: Box<ProtectedStartup>,
    workers: Workers,
}

enum State {
    Open(Live),
    Draining {
        live: Live,
        until: Instant,
        requested: bool,
    },
    Blocked {
        _held: Live,
    },
    Locked {
        rejected: bool,
    },
    Unlocking(Receiver<ColdStartup>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Open,
    Waiting,
    Blocked,
    Locked { rejected: bool },
    Unlocking,
}

pub(crate) struct AppLock {
    // Retain the originally selected root descriptor, not a new ambient path.
    root: Arc<ConfigRoot>,
    state: Option<State>,
}

impl AppLock {
    pub(crate) fn new(root: ConfigRoot, factor: &str) -> Result<Self, ColdStartupBlock> {
        let settings = match ColdStartup::admit(&root, Some(factor)) {
            ColdStartup::Active(settings) => settings,
            ColdStartup::Blocked(reason) => return Err(reason),
            ColdStartup::Inactive(_) => return Err(ColdStartupBlock::Storage),
        };
        Ok(Self {
            root: Arc::new(root),
            state: Some(open(settings)),
        })
    }

    pub(crate) fn phase(&self) -> Phase {
        match self.state.as_ref().expect("lock state") {
            State::Open(_) => Phase::Open,
            State::Draining { .. } => Phase::Waiting,
            State::Blocked { .. } => Phase::Blocked,
            State::Locked { rejected } => Phase::Locked {
                rejected: *rejected,
            },
            State::Unlocking(_) => Phase::Unlocking,
        }
    }

    /// No caller can reach the admissions while waiting, blocked or locked.
    pub(crate) fn open_workers(&mut self) -> Option<&mut Workers> {
        match self.state.as_mut()? {
            State::Open(live) => Some(&mut live.workers),
            _ => None,
        }
    }

    pub(crate) fn begin_lock(&mut self, now: Instant) {
        if self.phase() == Phase::Open {
            let Some(State::Open(live)) = self.state.take() else {
                unreachable!()
            };
            // Move the only work-admitting state first, before requesting stop.
            self.state = Some(State::Draining {
                live,
                until: now + DRAIN_BUDGET,
                requested: false,
            });
            self.poll(now);
        }
    }

    pub(crate) fn unlock(&mut self, factor: Zeroizing<String>) {
        if !matches!(self.phase(), Phase::Locked { .. }) || factor.is_empty() {
            return;
        }
        let (send, receive) = mpsc::channel();
        let root = Arc::clone(&self.root);
        self.state = Some(
            if thread::Builder::new()
                .name("Cold vault authentication".into())
                .spawn(move || {
                    let result = ColdStartup::admit(&root, Some(&factor));
                    drop(factor);
                    let _ = send.send(result);
                })
                .is_ok()
            {
                State::Unlocking(receive)
            } else {
                State::Locked { rejected: true }
            },
        );
    }

    /// Nonblocking frame tick: no child wait, password KDF or timed sleeps.
    pub(crate) fn poll(&mut self, now: Instant) {
        let state = self.state.take().expect("lock state");
        self.state = Some(match state {
            State::Draining {
                mut live,
                until,
                mut requested,
            } => {
                if now >= until {
                    State::Blocked { _held: live }
                } else {
                    if !requested && live.workers.fence() {
                        live.workers.request_stop();
                        requested = true;
                    }
                    if requested && live.workers.settled() {
                        // Drop the sole protected settings, data key and leases
                        // before making the Locked phase observable.
                        drop(live);
                        State::Locked { rejected: false }
                    } else {
                        State::Draining {
                            live,
                            until,
                            requested,
                        }
                    }
                }
            }
            State::Unlocking(receive) => match receive.try_recv() {
                Ok(ColdStartup::Active(settings)) => open(settings),
                Ok(_) | Err(TryRecvError::Disconnected) => State::Locked { rejected: true },
                Err(TryRecvError::Empty) => State::Unlocking(receive),
            },
            other => other,
        });
    }
}

fn open(settings: Box<ProtectedStartup>) -> State {
    State::Open(Live {
        _settings: settings,
        workers: Workers::new(),
    })
}

#[cfg(test)]
#[path = "app_lock_fixtures.rs"]
mod tests;
