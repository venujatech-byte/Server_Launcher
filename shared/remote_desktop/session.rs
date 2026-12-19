use super::credentials::DesktopProtocol;
use crate::config::{RemoteDesktopSettings, SshRemoteHost};

#[path = "session/bootstrap.rs"]
pub(crate) mod bootstrap;
#[path = "session/owned.rs"]
mod owned;
#[cfg(target_os = "linux")]
#[path = "session/protected_direct.rs"]
pub(crate) mod protected_direct;
#[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
#[path = "session/lab_owner.rs"]
pub(crate) mod lab_owner;

use crate::launcher_logs::{Run, Source, Stream};
pub(crate) use owned::ViewerRetirement;
use std::{
    collections::HashMap,
    io::{self, BufReader},
    path::Path,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

#[derive(Default)]
pub(crate) struct Sessions {
    open: HashMap<(String, DesktopProtocol), Session>,
    owned: owned::OwnedViewers,
    #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
    direct_fixture_trace: Option<Arc<std::sync::Mutex<Vec<String>>>>,
    #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
    lab_readback: Option<Arc<lab_owner::Readback>>,
    #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
    lab_pin_jobs: Option<std::sync::mpsc::Receiver<lab_owner::PinJob>>,
}

struct Session {
    control: owned::Control,
    edit: Arc<AtomicBool>,
    #[cfg(target_os = "linux")]
    protected: Option<protected_direct::Requests>,
}

pub(super) const EDIT_SETTINGS: &str = "server-launcher:edit-remote-desktop";

impl Sessions {
    pub(crate) fn open(
        &mut self,
        host: &SshRemoteHost,
        settings: &RemoteDesktopSettings,
        protocol: DesktopProtocol,
        config_path: &Path,
        theme: &str,
        ctx: &egui::Context,
    ) -> io::Result<()> {
        // Fence before focusing, encoding settings, or spawning a child.
        self.owned.ensure_admission()?;
        let key = (host.id.clone(), protocol);
        if self
            .open
            .get(&key)
            .is_some_and(|session| session.control.focus())
        {
            return Ok(());
        }
        // A legacy inline SSH password can still be required by the tunnel helper.
        // Do not silently fall back after a failed framed launch.
        let frame = if host.credential_ref.is_none() && !host.password.is_empty() {
            None
        } else {
            Some(bootstrap::encode(host, protocol, settings)?)
        };
        let mut command = Command::new(std::env::current_exe()?);
        command
            .arg(if frame.is_some() {
                "--remote-session-stdin"
            } else {
                "--remote-session"
            })
            .arg(&host.id)
            .arg(protocol.label())
            .arg(config_path)
            .arg(theme)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let run = Run::remote(&command, Source::RemoteDesktop, &host.id, Some(&host.name));
        let error_run = run.clone();
        let output_run = run.clone();
        let spawn_run = run.clone();
        let edit = Arc::new(AtomicBool::new(false));
        let pending_edit = edit.clone();
        let repaint = ctx.clone();
        let finished = ctx.clone();
        let control = self.owned.start(
            || crate::service::spawn_logged(&mut command, &spawn_run),
            frame,
            move |output| {
                owned::read_output(BufReader::new(output), |line| {
                    if line == EDIT_SETTINGS {
                        pending_edit.store(true, Ordering::Release);
                        repaint.request_repaint();
                    } else {
                        output_run.line(Stream::Stdout, line);
                    }
                })
            },
            move |errors| {
                let mut reader =
                    crate::service::LoggedReader::new(errors, error_run, Stream::Stderr);
                io::copy(&mut reader, &mut io::sink()).is_ok()
            },
            move |exit, killed| {
                run.finish(exit, killed);
                finished.request_repaint();
            },
        )?;
        self.open.insert(key, Session {
            control, edit,
            #[cfg(target_os = "linux")]
            protected: None,
        });
        Ok(())
    }

    pub(crate) fn has_open_windows(&mut self) -> bool {
        self.owned.collect();
        self.open.retain(|_, session| !session.control.closed());
        !self.open.is_empty()
    }

    pub(crate) fn open_count(&mut self, id: &str) -> usize {
        self.owned.collect();
        self.open.retain(|_, session| !session.control.closed());
        self.open
            .keys()
            .filter(|(host_id, _)| host_id == id)
            .count()
    }

    pub(crate) fn take_edit_request(&self) -> Option<(String, DesktopProtocol)> {
        self.open.iter().find_map(|(key, session)| {
            session
                .edit
                .swap(false, Ordering::AcqRel)
                .then(|| key.clone())
        })
    }

    pub(crate) fn idle_for_close(&mut self) -> bool {
        self.owned.idle()
    }

    /// Close admission before dropping all live focus channels. Removed rows
    /// already sent the same stop request; their owned receipts remain.
    #[allow(dead_code)] // The full app lock is intentionally not routed.
    pub(crate) fn fence_for_lock(&mut self) {
        self.owned.fence();
        self.open.clear();
    }

    #[allow(dead_code)] // A future coordinator supplies its own time budget.
    pub(crate) fn lock_retirement(&mut self) -> ViewerRetirement {
        self.owned.poll()
    }

    pub(crate) fn close_host(&mut self, id: &str) {
        self.open.retain(|(host_id, _), _| host_id != id);
    }
}
