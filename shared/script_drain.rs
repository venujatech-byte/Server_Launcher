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

#[cfg(target_os = "linux")]
use std::{
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    process::Child,
    sync::TryLockError,
};

pub(super) struct ScriptDrain(Mutex<State>);

struct State {
    accepting: bool,
    pending: Vec<Arc<Pending>>,
    #[cfg(target_os = "linux")]
    stop_owned: bool,
    #[cfg(target_os = "linux")]
    stop_unconfirmed: bool,
}

#[derive(Default)]
struct Pending {
    done: AtomicBool,
    #[cfg(target_os = "linux")]
    control: Mutex<StopHandle>,
}

#[cfg(target_os = "linux")]
#[derive(Default)]
enum StopHandle {
    #[default]
    Unattached,
    Unavailable,
    Owned(OwnedFd),
}

pub(super) struct Completion(Arc<Pending>);

impl ScriptDrain {
    pub(super) const fn new() -> Self {
        Self(Mutex::new(State {
            accepting: true,
            pending: Vec::new(),
            #[cfg(target_os = "linux")]
            stop_owned: false,
            #[cfg(target_os = "linux")]
            stop_unconfirmed: false,
        }))
    }

    pub(super) fn reserve(&self) -> Option<Completion> {
        let mut state = self.0.lock().ok()?;
        if !state.accepting {
            return None;
        }
        state
            .pending
            .retain(|pending| !pending.done.load(Ordering::Acquire));
        let pending = Arc::new(Pending::default());
        // Register before handing work to the OS, independently of the UI row.
        state.pending.push(Arc::clone(&pending));
        Some(Completion(pending))
    }

    /// Non-destructive preflight: observing a busy shell must not send it
    /// a signal or block the next command after a declined close.
    #[cfg(target_os = "linux")]
    pub(super) fn idle(&self) -> bool {
        self.0.try_lock().is_ok_and(|state| {
            state.accepting && !state.stop_unconfirmed
                && state.pending.iter().all(|p| p.done.load(Ordering::Acquire))
        })
    }

    pub(super) fn fence(&self) -> bool {
        self.0.try_lock().is_ok_and(|mut state| {
            state.accepting = false;
            true
        })
    }

    /// Bind only a freshly spawned, still-owned Child before its waiter starts.
    #[cfg(target_os = "linux")]
    #[allow(dead_code)] // Linux local Scripts is the current pidfd producer.
    pub(super) fn attach_owned_child(&self, receipt: &Completion, child: &Child) {
        // SAFETY: an owned, unreaped Child's PID cannot have been recycled.
        // A successful pidfd_open returns a new descriptor binding that child.
        let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, child.id() as libc::pid_t, 0u32) };
        let handle = if raw < 0 {
            StopHandle::Unavailable
        } else {
            // SAFETY: the nonnegative descriptor was just returned to us.
            StopHandle::Owned(unsafe { OwnedFd::from_raw_fd(raw as _) })
        };
        let Ok(mut state) = self.0.lock() else { return };
        if !state
            .pending
            .iter()
            .any(|pending| Arc::ptr_eq(pending, &receipt.0))
        {
            return;
        }
        match receipt.0.control.lock() {
            Ok(mut current) => {
                if state.stop_owned && !request_stop(&handle) {
                    state.stop_unconfirmed = true;
                }
                *current = handle;
            }
            Err(_) if state.stop_owned => state.stop_unconfirmed = true,
            Err(_) => {}
        }
    }

    /// Close admission and request graceful stop once. This is not a receipt.
    #[cfg(target_os = "linux")]
    #[allow(dead_code)] // Ordinary App Lock is not wired.
    pub(super) fn fence_and_request_owned_stop(&self) -> bool {
        let Ok(mut state) = self.0.try_lock() else {
            return false;
        };
        state.accepting = false;
        if !state.stop_owned {
            state.stop_owned = true;
            state
                .pending
                .retain(|pending| !pending.done.load(Ordering::Acquire));
            let missing = state.pending.iter().fold(false, |missing, pending| {
                let confirmed = match pending.control.try_lock() {
                    Ok(handle) => request_stop(&handle),
                    // The only independent holder clears the handle on finish.
                    Err(TryLockError::WouldBlock) => true,
                    Err(TryLockError::Poisoned(_)) => false,
                };
                missing | !confirmed
            });
            state.stop_unconfirmed |= missing;
        }
        true
    }

    pub(super) fn wait(&self, budget: Duration) -> bool {
        let budget = budget.min(Duration::from_secs(4));
        let start = Instant::now();
        loop {
            if let Ok(mut state) = self.0.try_lock() {
                if state.accepting {
                    return false;
                }
                #[cfg(target_os = "linux")]
                if state.stop_unconfirmed {
                    return false;
                }
                state
                    .pending
                    .retain(|pending| !pending.done.load(Ordering::Acquire));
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

#[cfg(target_os = "linux")]
fn request_stop(handle: &StopHandle) -> bool {
    match handle {
        // An admitted launch will check the pending request when it binds.
        StopHandle::Unattached => true,
        StopHandle::Unavailable => false,
        StopHandle::Owned(fd) => {
            // SAFETY: this descriptor refers only to our own unreaped-at-open Child.
            let result = unsafe {
                libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    fd.as_raw_fd(),
                    libc::SIGTERM,
                    std::ptr::null::<libc::siginfo_t>(),
                    0u32,
                )
            };
            // ESRCH confirms no running target; the actual wait/EOF is still required.
            result == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        }
    }
}

impl Completion {
    pub(super) fn spawn_failed(self) {
        self.confirm();
    }

    #[cfg(target_os = "linux")]
    fn clear_child(&self) {
        let mut control = self
            .0
            .control
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *control = StopHandle::Unattached;
    }

    fn confirm(&self) {
        #[cfg(target_os = "linux")]
        self.clear_child();
        self.0.done.store(true, Ordering::Release);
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
        self.finish_pipes_with_cleanup(exit, readers, true);
    }

    #[cfg(target_os = "linux")]
    pub(super) fn finish_pipes_with_cleanup(
        self,
        exit: Option<ExitStatus>,
        readers: [Option<JoinHandle<bool>>; 2],
        cleaned: bool,
    ) {
        self.complete(exit, readers, cleaned, |reached_eof| reached_eof);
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
            self.confirm();
        }
        // Dropping a receipt without proof never counts as completion.
    }
}

#[cfg(target_os = "linux")]
impl Drop for Completion {
    fn drop(&mut self) {
        self.clear_child();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn busy_preflight_does_not_fence_or_signal_a_live_owner() {
        let owner = ScriptDrain::new();
        assert!(owner.idle());
        let live = owner.reserve().unwrap();
        assert!(!owner.idle());
        owner.reserve().unwrap().spawn_failed();
        assert!(!owner.idle());
        live.spawn_failed();
        assert!(owner.idle());
        assert!(owner.fence() && !owner.idle() && owner.wait(Duration::ZERO));
    }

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

#[cfg(all(test, target_os = "linux"))]
#[path = "script_drain_owned_fixtures.rs"]
mod owned_fixtures;
