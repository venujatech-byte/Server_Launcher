//! Lab-only use of the actual owned viewer supervisor. The child validates
//! its scoped bootstrap, acknowledges focus/EOF, and never opens a network.
use super::{bootstrap, owned, DesktopProtocol, Session, Sessions};
use crate::config::SshRemoteHost;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    io::{self, Read},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{net::UnixDatagram, process::CommandExt},
    },
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

#[path = "lab_tls.rs"]
mod lab_tls;
#[path = "../../storage/protected_rdp_broker_socket.rs"]
mod wire;
pub(crate) use lab_tls::expected_pin;
pub(crate) use wire::{PinReply, PinRequest};

pub(crate) const ID: &str = "owned-rdp-lab";
const HOST: &str = "certificate.invalid";
const FD: &str = "SL_VIEWER_LAB_CONTROL_FD";
const HELLO: u8 = 0x41;
const READY: u8 = 0x42;
const FOCUS: u8 = 0x43;
const JOIN: u8 = 0x44;
const TLS_READY: u8 = 0x45;
const TLS_DENIED: u8 = 0x46;

pub(crate) fn admits(host: &SshRemoteHost) -> bool {
    host.id == ID
        && host.host == HOST
        && host.password.is_empty()
        && crate::remote_desktop::credentials::references(host)
            .next()
            .is_none()
        && host.rdp.as_ref().is_some_and(|profile| {
            profile.enabled
                && !profile.tunnel_via_ssh
                && profile.gateway.is_empty()
                && profile.clipboard == crate::remote_desktop::profile::Clipboard::Off
                && profile.audio != crate::remote_desktop::profile::Audio::Ssh
                && profile.drives.is_empty()
        })
}

#[derive(Default)]
pub(super) struct Readback {
    ready: AtomicBool,
    focused: AtomicBool,
    exit: AtomicU8,
    tls: AtomicU8,
}

pub(crate) struct PinJob {
    pub(crate) request: PinRequest,
    pub(crate) reply: SyncSender<PinReply>,
}

impl Sessions {
    pub(crate) fn lab_tls_verdict(&self) -> Option<bool> {
        match self.lab_readback.as_ref()?.tls.load(Ordering::Acquire) {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }

    pub(crate) fn take_lab_pin_job(&self) -> Option<PinJob> {
        self.lab_pin_jobs.as_ref()?.try_recv().ok()
    }

    pub(crate) fn lab_readback(&self) -> (bool, bool, Option<bool>) {
        let Some(state) = &self.lab_readback else {
            return (false, false, None);
        };
        (
            state.ready.load(Ordering::Acquire),
            state.focused.load(Ordering::Acquire),
            match state.exit.load(Ordering::Acquire) {
                0 => None,
                code => Some(code == 1),
            },
        )
    }

    pub(crate) fn open_owned_rdp_lab(
        &mut self,
        frame: Zeroizing<Vec<u8>>,
        ctx: &egui::Context,
    ) -> io::Result<bool> {
        self.owned.ensure_admission()?;
        let key = (ID.into(), DesktopProtocol::Rdp);
        if self
            .open
            .get(&key)
            .is_some_and(|session| session.control.focus())
        {
            return Ok(false);
        }
        let (parent, child) = wire::pair()?;
        parent.set_read_timeout(Some(Duration::from_millis(25)))?;
        parent.set_write_timeout(Some(Duration::from_millis(25)))?;
        let seal: [u8; 32] = Sha256::digest(&frame).into();
        let state = Arc::new(Readback::default());
        let (requests, jobs) = mpsc::sync_channel(1);
        let polls = observer(parent, seal, state.clone(), ctx.clone(), requests);
        let completed = state.clone();
        let closed = ctx.clone();
        let control = self.owned.start_observed(
            || spawn(child),
            Some(frame),
            Some(Box::new(polls)),
            |mut stdout| io::copy(&mut stdout, &mut io::sink()).is_ok(),
            |mut stderr| io::copy(&mut stderr, &mut io::stderr()).is_ok(),
            move |exit, killed| {
                let clean = !killed && exit.is_some_and(|status| status.success());
                completed
                    .exit
                    .store(if clean { 1 } else { 2 }, Ordering::Release);
                closed.request_repaint();
            },
        )?;
        self.open.insert(
            key,
            Session {
                control,
                edit: Arc::new(AtomicBool::new(false)),
                protected: None,
            },
        );
        self.lab_readback = Some(state);
        self.lab_pin_jobs = Some(jobs);
        Ok(true)
    }
}

fn observer(
    socket: UnixDatagram,
    seal: [u8; 32],
    state: Arc<Readback>,
    ctx: egui::Context,
    requests: SyncSender<PinJob>,
) -> impl FnMut(u32) -> io::Result<()> + Send {
    let mut awaiting_join = true;
    let mut awaiting_reply: Option<(Receiver<PinReply>, Instant)> = None;
    let deadline = Instant::now() + Duration::from_secs(3);
    move |pid| {
        if let Some((reply, limit)) = &awaiting_reply {
            match reply.try_recv() {
                Ok(reply) => {
                    wire::send(&socket, &reply.encode())?;
                    awaiting_reply = None;
                }
                Err(TryRecvError::Empty) if Instant::now() < *limit => return Ok(()),
                Err(_) => return Err(refused()),
            }
        }
        match wire::receive(&socket, pid) {
            // On Linux a credential-enabled socket can acquire an address on
            // its first send. Join after the child has checked both ends are
            // anonymous, but before the parent sends the profile attestation.
            Ok(bytes) if awaiting_join && bytes.as_slice() == [JOIN] => {
                wire::send(&socket, &tagged(HELLO, seal))?;
                awaiting_join = false;
            }
            Ok(bytes)
                if !awaiting_join
                    && !state.ready.load(Ordering::Acquire)
                    && bytes.as_slice() == tagged(READY, seal) =>
            {
                state.ready.store(true, Ordering::Release);
                ctx.request_repaint();
            }
            Ok(bytes) if state.ready.load(Ordering::Acquire) && bytes.as_slice() == [FOCUS] => {
                state.focused.store(true, Ordering::Release);
                ctx.request_repaint();
            }
            Ok(bytes)
                if state.ready.load(Ordering::Acquire)
                    && state.tls.load(Ordering::Acquire) == 0 =>
            {
                if bytes.as_slice() == [TLS_READY] || bytes.as_slice() == [TLS_DENIED] {
                    state
                        .tls
                        .store(if bytes.as_slice() == [TLS_READY] { 1 } else { 2 }, Ordering::Release);
                } else {
                    let request = PinRequest::decode(&bytes)?;
                    let (reply, waiting) = mpsc::sync_channel(1);
                    requests
                        .try_send(PinJob { request, reply })
                        .map_err(|_| refused())?;
                    awaiting_reply = Some((waiting, Instant::now() + Duration::from_secs(4)));
                }
                ctx.request_repaint();
            }
            Ok(_) => {
                eprintln!("Protected RDP lab: unexpected child acknowledgement.");
                return Err(refused());
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                if !state.ready.load(Ordering::Acquire) && Instant::now() >= deadline {
                    eprintln!("Protected RDP lab: child readiness acknowledgement timed out (awaiting join: {awaiting_join}).");
                    return Err(io::ErrorKind::TimedOut.into());
                }
            }
            Err(error) => {
                eprintln!(
                    "Protected RDP lab: child acknowledgement rejected ({:?}).",
                    error.kind()
                );
                return Err(error);
            }
        }
        Ok(())
    }
}

fn tagged(kind: u8, seal: [u8; 32]) -> [u8; 33] {
    let mut frame = [kind; 33];
    frame[1..].copy_from_slice(&seal);
    frame
}

fn refused() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "Protected RDP lab selection refused.",
    )
}

fn spawn(socket: UnixDatagram) -> io::Result<std::process::Child> {
    let fd = socket.as_raw_fd();
    let parent = std::process::id();
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["--remote-session-stdin", ID, "RDP"])
        .env(FD, fd.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // SAFETY: pre-exec uses only syscalls and error values. The borrowed
    // socket is open through spawn and remains close-on-exec in the parent.
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::getppid() as u32 != parent {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let old = libc::fcntl(fd, libc::F_GETFD);
            if old < 0 || libc::fcntl(fd, libc::F_SETFD, old & !libc::FD_CLOEXEC) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    command.spawn()
}

pub(crate) fn child(args: &[std::ffi::OsString]) -> io::Result<()> {
    let [mode, id, protocol] = args else {
        return Err(refused());
    };
    if mode.as_os_str() != OsStr::new("--remote-session-stdin")
        || id.as_os_str() != OsStr::new(ID)
        || protocol.as_os_str() != OsStr::new("RDP")
    {
        return Err(refused());
    }
    let fd = std::env::var(FD)
        .ok()
        .and_then(|s| s.parse::<libc::c_int>().ok())
        .filter(|fd| *fd >= 3)
        .ok_or_else(refused)?;
    std::env::remove_var(FD);
    // SAFETY: the fd is supplied solely for adoption in this child. Reject
    // closed/invalid slots and set close-on-exec before any work can spawn.
    let socket = unsafe {
        let old = libc::fcntl(fd, libc::F_GETFD);
        if old < 0 || libc::fcntl(fd, libc::F_SETFD, old | libc::FD_CLOEXEC) < 0 {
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
    // SAFETY: getppid takes no arguments. Kernel message credentials are
    // checked against the actual direct parent, not configuration data.
    let parent = unsafe { libc::getppid() } as u32;
    wire::send(&socket, &[JOIN])?;
    let hello = wire::receive(&socket, parent)?;
    let mut input = io::stdin().lock();
    let (host, settings) = bootstrap::read(&mut input, ID, DesktopProtocol::Rdp)?;
    if !admits(&host) {
        return Err(refused());
    }
    let frame =
        bootstrap::encode_protected_credential_free(&host, DesktopProtocol::Rdp, &settings)?;
    let seal: [u8; 32] = Sha256::digest(&frame).into();
    if hello.as_slice() != tagged(HELLO, seal) {
        return Err(refused());
    }
    wire::send(&socket, &tagged(READY, seal))?;
    let entered = lab_tls::attempt(&host, socket.try_clone()?)?;
    wire::send(&socket, &[if entered { TLS_READY } else { TLS_DENIED }])?;
    // Owning stdin until EOF preserves focus and the ordinary lifetime
    // fence. No ambient config, trust/provider I/O or device network.
    let mut byte = [0u8; 1];
    while input.read(&mut byte)? != 0 {
        if byte != [b'f'] {
            return Err(refused());
        }
        wire::send(&socket, &[FOCUS])?;
    }
    Ok(())
}
