//! Linux direct RDP has a read-only trust channel to the live profile owner.
use super::{bootstrap, owned::ChildObserver, DesktopProtocol, Session, Sessions};
use crate::{
    config::{RemoteDesktopSettings, SshRemoteHost},
    remote_desktop::{
        rdp::pin_binding::{self, Route},
        trust::PinStore,
    },
};
use launcher_core::vault::profile::ProtectedRevision;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{net::UnixDatagram, process::CommandExt},
    },
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

#[path = "../../storage/protected_rdp_broker_socket.rs"]
mod wire;
pub(crate) use wire::{Approval, PinReply, PinRequest};

pub(crate) const AUTH_FD: &str = "SL_OWNED_RDP_FD";
const JOIN: &[u8] = &[0x71];
const HELLO: u8 = 0x72;
const READY: u8 = 0x73;

fn refused() -> io::Error {
    io::Error::other("Protected direct RDP trust is unavailable. Reopen the launcher and verify an exact saved pin.")
}

pub(crate) fn scope(host: &SshRemoteHost) -> io::Result<String> {
    let profile = host
        .rdp
        .as_ref()
        .filter(|profile| profile.enabled)
        .ok_or_else(refused)?;
    if !host.password.is_empty()
        || host.credential_ref.is_some()
        || profile.credential_ref.is_some()
        || profile.audio == crate::remote_desktop::profile::Audio::Ssh
    {
        return Err(io::Error::other(
            "Protected direct RDP does not use a saved password or SSH audio.",
        ));
    }
    pin_binding::endpoint(host, Route::Direct).map_err(|_| {
        io::Error::other(
            "Protected RDP requires an exact direct endpoint without SSH or a gateway.",
        )
    })
}

pub(crate) struct Binding {
    pub(crate) id: String,
    pub(crate) home: PathBuf,
    pub(crate) revision: ProtectedRevision,
    pub(crate) scope: String,
    pub(crate) vacancy: bool,
    pub(crate) review: Option<(Approval, crate::app::ProtectedPinReview)>,
}
pub(crate) struct Launch {
    pub(crate) binding: Binding,
    pub(crate) frame: Zeroizing<Vec<u8>>,
}
pub(super) struct Requests {
    binding: Binding,
    receiver: Receiver<(PinRequest, SyncSender<PinReply>)>,
}

impl Sessions {
    pub(crate) fn open_protected_direct(
        &mut self,
        launch: Launch,
        theme: &str,
        ctx: &egui::Context,
    ) -> io::Result<()> {
        self.owned.ensure_admission()?;
        let key = (launch.binding.id.clone(), DesktopProtocol::Rdp);
        if self
            .open
            .get(&key)
            .is_some_and(|session| session.control.focus())
        {
            return Ok(());
        }
        let (parent, child) = wire::pair()?;
        parent.set_read_timeout(Some(Duration::from_millis(25)))?;
        parent.set_write_timeout(Some(Duration::from_millis(25)))?;
        let (sender, receiver) = mpsc::sync_channel(1);
        let seal = seal(&launch.frame, theme);
        let observe = observer(
            parent,
            seal,
            launch.binding.scope.clone(),
            sender,
            ctx.clone(),
        );
        let repaint = ctx.clone();
        let edit = Arc::new(AtomicBool::new(false));
        let edit_request = edit.clone();
        #[cfg(all(feature = "protected-startup-lab", debug_assertions))]
        let (stdout_trace, exit_trace) = {
            let trace = Arc::new(std::sync::Mutex::new(Vec::new()));
            self.direct_fixture_trace = Some(trace.clone());
            (trace.clone(), trace)
        };
        #[cfg(all(feature = "protected-startup-lab", debug_assertions))]
        let child_repaint = ctx.clone();
        let control = self.owned.start_observed(
            || spawn(child, &launch.binding.id, theme),
            Some(launch.frame),
            Some(observe),
            move |out| {
                super::owned::read_output(io::BufReader::new(out), |line| {
                    #[cfg(all(feature = "protected-startup-lab", debug_assertions))]
                    if let Some(tag) =
                        line.strip_prefix(crate::remote_desktop::rdp::launch_fixture::MARKER)
                    {
                        if matches!(
                            tag,
                            "retry"
                                | "dial"
                                | "gate"
                                | "reconnect"
                                | "peer-closed"
                                | "focus"
                                | "eof"
                                | "done"
                                | "stale"
                                | "mismatch"
                                | "declined"
                                | "vault-review"
                                | "failure"
                        ) {
                            let mut trace = stdout_trace.lock().unwrap();
                            if trace.len() < 32 {
                                trace.push(tag.to_owned());
                            }
                            child_repaint.request_repaint();
                        }
                    }
                    if line == super::EDIT_SETTINGS {
                        edit_request.store(true, Ordering::Release);
                    }
                })
            },
            |mut errors| io::copy(&mut errors, &mut io::sink()).is_ok(),
            move |exit, killed| {
                #[cfg(all(feature = "protected-startup-lab", debug_assertions))]
                exit_trace.lock().unwrap().push(
                    if !killed && exit.is_some_and(|status| status.success()) {
                        "exit".into()
                    } else {
                        "bad-exit".into()
                    },
                );
                let _ = (exit, killed);
                repaint.request_repaint();
            },
        )?;
        self.open.insert(
            key,
            Session {
                control,
                edit,
                protected: Some(Requests {
                    binding: launch.binding,
                    receiver,
                }),
            },
        );
        Ok(())
    }

    pub(crate) fn serve_protected_direct(
        &mut self,
        mut verify: impl FnMut(&mut Binding, PinRequest) -> PinReply,
    ) {
        for session in self.open.values_mut() {
            let Some(requests) = &mut session.protected else {
                continue;
            };
            if let Ok((request, reply)) = requests.receiver.try_recv() {
                let bound = if session.control.closed() {
                    PinReply::Denied
                } else {
                    verify(&mut requests.binding, request)
                };
                let _ = reply.try_send(bound);
            }
        }
    }

    #[cfg(all(feature = "protected-startup-lab", debug_assertions))]
    pub(crate) fn protected_direct_fixture_trace(&self) -> Vec<String> {
        self.direct_fixture_trace
            .as_ref()
            .map(|trace| trace.lock().unwrap().clone())
            .unwrap_or_default()
    }
}

fn observer(
    socket: UnixDatagram,
    seal: [u8; 32],
    scope: String,
    jobs: SyncSender<(PinRequest, SyncSender<PinReply>)>,
    ctx: egui::Context,
) -> ChildObserver {
    let mut phase = 0;
    let mut reply: Option<(Receiver<PinReply>, Instant)> = None;
    let startup = Instant::now() + Duration::from_secs(4);
    Box::new(move |pid| {
        if let Some((waiting, deadline)) = &reply {
            match waiting.try_recv() {
                Ok(answer) => {
                    wire::send(&socket, &answer.encode())?;
                    reply = None;
                }
                Err(TryRecvError::Empty) if Instant::now() < *deadline => return Ok(()),
                Err(_) => return Err(refused()),
            }
        }
        match wire::receive(&socket, pid) {
            Ok(bytes) if phase == 0 && bytes == JOIN => {
                wire::send(&socket, &tagged(HELLO, seal))?;
                phase = 1;
            }
            Ok(bytes) if phase == 1 && bytes == tagged(READY, seal) => {
                phase = 2;
            }
            Ok(bytes) if phase == 2 => {
                let request = PinRequest::decode(&bytes)?;
                if match &request {
                    PinRequest::Lookup(selected) => selected != &scope,
                    PinRequest::Remember(_) => true,
                    _ => false,
                } {
                    wire::send(&socket, &PinReply::Denied.encode())?;
                    return Err(refused());
                }
                let (sender, waiting) = mpsc::sync_channel(1);
                jobs.try_send((request, sender)).map_err(|_| refused())?;
                reply = Some((waiting, Instant::now() + Duration::from_secs(4)));
                ctx.request_repaint();
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) && (phase == 2 || Instant::now() < startup) => {}
            _ => return Err(refused()),
        }
        Ok(())
    })
}

pub(crate) struct Client {
    store: wire::ClientPins,
    retired: std::sync::Mutex<bool>,
    attempt: std::sync::Mutex<()>,
}

impl Client {
    pub(crate) fn claim_attempt(&self) -> io::Result<std::sync::MutexGuard<'_, ()>> {
        self.attempt.try_lock().map_err(|_| io::Error::other("The previous protected RDP negotiation is still active."))
    }

    // Serialize requests. If a reply is denied, malformed or late, retire
    // this channel so that no later connection can consume a stale reply.
    fn request<T>(&self, request: impl FnOnce(&wire::ClientPins) -> io::Result<T>) -> io::Result<T> {
        let mut retired = self.retired.lock().map_err(|_| refused())?;
        if *retired {
            return Err(refused());
        }
        request(&self.store).map_err(|_| {
            *retired = true;
            refused()
        })
    }

    pub(crate) fn pin(&self) -> io::Result<Option<String>> { self.request(|store| store.lookup()) }

    pub(crate) fn exact_pin(&self) -> io::Result<String> { self.pin()?.ok_or_else(refused) }

    pub(crate) fn stage(&self, fingerprint: &str) -> io::Result<Approval> {
        self.request(|store| store.stage(fingerprint))
    }

    pub(crate) fn answer(&self, ticket: Approval, confirm: bool) -> io::Result<()> {
        self.request(|store| store.answer(ticket, confirm))
    }
}

fn seal(frame: &[u8], theme: &str) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"ServerLauncher owned protected direct RDP v1");
    hash.update((frame.len() as u64).to_le_bytes());
    hash.update(frame);
    hash.update(theme.as_bytes());
    hash.finalize().into()
}
fn tagged(tag: u8, digest: [u8; 32]) -> [u8; 33] {
    let mut packet = [tag; 33];
    packet[1..].copy_from_slice(&digest);
    packet
}

fn spawn(socket: UnixDatagram, id: &str, theme: &str) -> io::Result<std::process::Child> {
    let fd = socket.as_raw_fd();
    let parent = std::process::id();
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["--remote-session-stdin", id, "RDP", theme])
        .env(AUTH_FD, fd.to_string())
        .env_remove("SERVER_LAUNCHER_ASKPASS_HOST")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(all(feature = "protected-startup-lab", debug_assertions))]
    let display = crate::remote_desktop::rdp::launch_fixture::take_child_display(id)?;
    #[cfg(all(feature = "protected-startup-lab", debug_assertions))]
    let display_fd = display.as_ref().map(AsRawFd::as_raw_fd);
    #[cfg(all(feature = "protected-startup-lab", debug_assertions))]
    if let Some(fd) = display_fd {
        command
            .env("WAYLAND_SOCKET", fd.to_string())
            .env("WAYLAND_DISPLAY", "private-inherited");
    }
    // SAFETY: only syscalls and stack values are used after fork.
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0
                || libc::getppid() as u32 != parent
            {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let flags = libc::fcntl(fd, libc::F_GETFD);
            if flags < 0 || libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0 {
                return Err(io::Error::last_os_error());
            }
            #[cfg(all(feature = "protected-startup-lab", debug_assertions))]
            if let Some(display_fd) = display_fd {
                let flags = libc::fcntl(display_fd, libc::F_GETFD);
                if flags < 0
                    || libc::fcntl(display_fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0
                {
                    return Err(io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    command.spawn()
}

pub(crate) fn admit_child(
    args: &[OsString],
) -> io::Result<(SshRemoteHost, RemoteDesktopSettings, String, Arc<Client>)> {
    let [flag, id, protocol, theme] = args else {
        return Err(refused());
    };
    if flag != "--remote-session-stdin" || protocol != "RDP" {
        return Err(refused());
    }
    let id = id.to_str().ok_or_else(refused)?;
    let theme = theme.to_str().ok_or_else(refused)?.to_owned();
    let fd = std::env::var(AUTH_FD)
        .ok()
        .and_then(|value| value.parse::<libc::c_int>().ok())
        .filter(|fd| *fd >= 3)
        .ok_or_else(refused)?;
    std::env::remove_var(AUTH_FD);
    // SAFETY: this process adopts the checked, exclusively delegated FD.
    let socket = unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags < 0 || libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) < 0 {
            return Err(refused());
        }
        let owned = OwnedFd::from_raw_fd(fd);
        let mut kind: libc::c_int = 0;
        let mut length = std::mem::size_of_val(&kind) as libc::socklen_t;
        if libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_TYPE,
            (&mut kind as *mut libc::c_int).cast(),
            &mut length,
        ) != 0
            || length as usize != std::mem::size_of_val(&kind)
            || kind != libc::SOCK_DGRAM
        {
            return Err(refused());
        }
        UnixDatagram::from(owned)
    };
    if !socket.local_addr()?.is_unnamed() || !socket.peer_addr()?.is_unnamed() {
        return Err(refused());
    }
    // The pair and SCM_CREDENTIALS authenticate this child's actual direct
    // parent. Even a self-created pair cannot read ambient protected data;
    // only the real app can consult its own in-memory authenticated owner.
    let parent = unsafe { libc::getppid() } as u32;
    wire::send(&socket, JOIN)?;
    let hello = wire::receive(&socket, parent)?;
    let (host, settings) = bootstrap::read(&mut io::stdin().lock(), id, DesktopProtocol::Rdp)?;
    let scope = scope(&host)?;
    let frame =
        bootstrap::encode_protected_credential_free(&host, DesktopProtocol::Rdp, &settings)?;
    let binding = seal(&frame, &theme);
    if hello != tagged(HELLO, binding) {
        return Err(refused());
    }
    wire::send(&socket, &tagged(READY, binding))?;
    Ok((
        host,
        settings,
        theme,
        Arc::new(Client {
            store: wire::ClientPins::new(socket, scope),
            retired: std::sync::Mutex::new(false),
            attempt: std::sync::Mutex::new(()),
        }),
    ))
}
