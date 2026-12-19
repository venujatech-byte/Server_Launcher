//! Linux unnamed datagram custody. Kernel messages identify
//! the actual sending process, not just the original socketpair creator.
use crate::remote_desktop::trust::PinStore;
use zeroize::Zeroizing;
use std::{
    io,
    mem::{size_of, size_of_val, zeroed},
    os::{fd::AsRawFd, unix::net::UnixDatagram},
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

const CAP: usize = 1 + 4096; // Tag and a bounded credential or two digests.
pub(crate) const MAX_PASSWORD: usize = CAP - 1;
pub(super) const LOOKUP: u8 = 1;
pub(super) const REMEMBER: u8 = 2;
pub(super) const MISSING: u8 = 3;
pub(super) const PIN: u8 = 4;
pub(super) const SAVED: u8 = 5;
pub(super) const DENIED: u8 = 6;
const STAGE: u8 = 7;
const CONFIRM: u8 = 8;
const CANCEL: u8 = 9;
const STAGED: u8 = 10;
const CANCELLED: u8 = 11;
const REPLACE: u8 = 12;
const LOGIN: u8 = 13;
const PASSWORD: u8 = 14;
const SSH_PASSWORD: u8 = 15;
const VNC_PASSWORD: u8 = 16;
const HAS_LOGIN: u8 = 17;

pub(crate) type Approval = [u8; 16];

fn refuse() -> io::Error {
    io::ErrorKind::PermissionDenied.into()
}

pub(super) fn checked_hash(bytes: &[u8]) -> io::Result<String> {
    if bytes.len() != 64 || !bytes.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(refuse());
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| refuse())
}

pub(crate) enum PinRequest {
    Lookup(String),
    Remember(String),
    Stage(String),
    Replace { previous: String, presented: String },
    Confirm(Approval),
    Cancel(Approval),
    Login(String),
    SshPassword,
    VncPassword,
    HasLogin,
}

impl PinRequest {
    pub(super) fn decode(frame: &[u8]) -> io::Result<Self> {
        match frame {
            [LOOKUP, hash @ ..] => Ok(Self::Lookup(checked_hash(hash)?)),
            [REMEMBER, hash @ ..] => Ok(Self::Remember(checked_hash(hash)?)),
            [STAGE, hash @ ..] => Ok(Self::Stage(checked_hash(hash)?)),
            [REPLACE, hashes @ ..] if hashes.len() == 128 => {
                let (previous, presented) = hashes.split_at(64);
                Ok(Self::Replace {
                    previous: checked_hash(previous)?,
                    presented: checked_hash(presented)?,
                })
            }
            [CONFIRM, ticket @ ..] => Ok(Self::Confirm(ticket.try_into().map_err(|_| refuse())?)),
            [CANCEL, ticket @ ..] => Ok(Self::Cancel(ticket.try_into().map_err(|_| refuse())?)),
            [LOGIN, hash @ ..] => Ok(Self::Login(checked_hash(hash)?)),
            [SSH_PASSWORD] => Ok(Self::SshPassword),
            [VNC_PASSWORD] => Ok(Self::VncPassword),
            [HAS_LOGIN] => Ok(Self::HasLogin),
            _ => Err(refuse()),
        }
    }
}

pub(crate) enum PinReply {
    Missing,
    Stored(String),
    Saved,
    Denied,
    Staged(Approval),
    Cancelled,
    Password(Zeroizing<String>),
}

impl PinReply {
    pub(super) fn encode(self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(match self {
            Self::Missing => vec![MISSING],
            Self::Stored(pin) => frame(PIN, &pin),
            Self::Saved => vec![SAVED],
            Self::Denied => vec![DENIED],
            Self::Staged(ticket) => tagged(STAGED, &ticket),
            Self::Cancelled => vec![CANCELLED],
            Self::Password(password) => tagged(PASSWORD, password.as_bytes()),
        })
    }
}

fn frame(tag: u8, value: &str) -> Vec<u8> {
    tagged(tag, value.as_bytes())
}

fn tagged(tag: u8, value: &[u8]) -> Vec<u8> {
    let mut frame = vec![tag];
    frame.extend_from_slice(value);
    frame
}

pub(crate) struct ClientPins {
    socket: Mutex<UnixDatagram>,
    parent: u32,
    scope: String,
    receipt: Arc<AtomicU8>,
}

impl ClientPins {
    pub(crate) fn new(socket: UnixDatagram, scope: String) -> Self {
        // SAFETY: getppid takes no arguments; authenticate the actual sender per reply.
        Self {
            socket: Mutex::new(socket),
            parent: unsafe { libc::getppid() } as u32,
            scope,
            receipt: Arc::new(AtomicU8::new(0)),
        }
    }

    pub(super) fn receipt(&self) -> impl Fn() -> Option<bool> + 'static {
        let receipt = self.receipt.clone();
        move || match receipt.load(Ordering::Acquire) {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }

    fn exchange(&self, request: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
        let socket = self.socket.lock().map_err(|_| refuse())?;
        send(&socket, request)?;
        receive(&socket, self.parent)
    }

    fn password(&self, request: &[u8]) -> io::Result<Option<Zeroizing<String>>> {
        let reply = self.exchange(request)?;
        match reply.as_slice() {
            [PASSWORD, text @ ..] if !text.is_empty() => {
                let text = std::str::from_utf8(text).map_err(|_| refuse())?;
                Ok(Some(Zeroizing::new(text.to_owned())))
            }
            [MISSING] => Ok(None),
            _ => Err(refuse()),
        }
    }

    pub(super) fn login(&self, pin: &str) -> io::Result<Option<Zeroizing<String>>> {
        self.password(&frame(LOGIN, pin))
    }

    pub(super) fn ssh_password(&self) -> io::Result<Option<Zeroizing<String>>> {
        self.password(&[SSH_PASSWORD])
    }

    pub(super) fn vnc_password(&self) -> io::Result<Option<Zeroizing<String>>> {
        self.password(&[VNC_PASSWORD])
    }

    pub(super) fn has_login(&self) -> io::Result<bool> {
        match self.exchange(&[HAS_LOGIN])?.as_slice() {
            [SAVED] => Ok(true),
            [MISSING] => Ok(false),
            _ => Err(refuse()),
        }
    }

    pub(super) fn stage(&self, previous: Option<&str>, fingerprint: &str) -> io::Result<Approval> {
        let message = if let Some(previous) = previous {
            if previous.len() != 64 || fingerprint.len() != 64 {
                return Err(refuse());
            }
            frame(REPLACE, &format!("{previous}{fingerprint}"))
        } else {
            frame(STAGE, fingerprint)
        };
        match self.exchange(&message)?.as_slice() {
            [STAGED, ticket @ ..] => ticket.try_into().map_err(|_| refuse()),
            _ => Err(refuse()),
        }
    }

    pub(super) fn answer(&self, ticket: Approval, confirm: bool) -> io::Result<()> {
        let (command, expected) = if confirm { (CONFIRM, SAVED) } else { (CANCEL, CANCELLED) };
        if self.exchange(&tagged(command, &ticket))?.as_slice() == [expected] { Ok(()) } else { Err(refuse()) }
    }
}

impl PinStore for ClientPins {
    fn lookup(&self) -> io::Result<Option<String>> {
        match self.exchange(&frame(LOOKUP, &self.scope))?.as_slice() {
            [MISSING] => Ok(None),
            [PIN, hash @ ..] => checked_hash(hash).map(Some),
            _ => Err(refuse()),
        }
    }

    fn persist(&self, fingerprint: &str) -> io::Result<()> {
        match self.exchange(&frame(REMEMBER, fingerprint))?.as_slice() {
            [SAVED] => {
                self.receipt.store(1, Ordering::Release);
                Ok(())
            }
            [DENIED] => {
                self.receipt.store(2, Ordering::Release);
                Err(refuse())
            }
            _ => Err(refuse()),
        }
    }
}

pub(super) fn pair() -> io::Result<(UnixDatagram, UnixDatagram)> {
    let sockets = UnixDatagram::pair()?;
    for sock in [&sockets.0, &sockets.1] {
        let yes: libc::c_int = 1;
        // SAFETY: reads one live integer and uses the borrowed descriptor.
        let rc = unsafe {
            libc::setsockopt(
                sock.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PASSCRED,
                (&yes as *const libc::c_int).cast(),
                size_of_val(&yes) as libc::socklen_t,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        sock.set_read_timeout(Some(Duration::from_secs(5)))?;
        sock.set_write_timeout(Some(Duration::from_secs(5)))?;
    }
    Ok(sockets)
}

pub(super) fn send(sock: &UnixDatagram, frame: &[u8]) -> io::Result<()> {
    if frame.is_empty() || frame.len() > CAP {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if sock.send(frame)? != frame.len() {
        return Err(io::ErrorKind::WriteZero.into());
    }
    Ok(())
}

pub(super) fn receive(sock: &UnixDatagram, pid: u32) -> io::Result<Zeroizing<Vec<u8>>> {
    let mut frame = Zeroizing::new(vec![0u8; CAP]);
    let mut control = [0usize; 16];
    let mut iov = libc::iovec {
        iov_base: frame.as_mut_ptr().cast(),
        iov_len: frame.len(),
    };
    // SAFETY: null/default fields are valid for a connected datagram. The
    // aligned control buffer and frame remain live for the whole recvmsg.
    let mut msg: libc::msghdr = unsafe { zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = control.as_mut_ptr().cast();
    msg.msg_controllen = size_of_val(&control);
    let len = unsafe { libc::recvmsg(sock.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC) };
    if len < 0 {
        return Err(io::Error::last_os_error());
    }

    let mut credential = None;
    let mut unexpected = false;
    // SAFETY: Linux writes the ancillary headers. Bound reads by their
    // declared type/length; release any received descriptors before rejecting.
    unsafe {
        let mut header = libc::CMSG_FIRSTHDR(&msg);
        while let Some(item) = header.as_ref() {
            let data = libc::CMSG_DATA(header);
            let bytes = item.cmsg_len.saturating_sub(libc::CMSG_LEN(0) as usize);
            let offset = (data as usize).saturating_sub(msg.msg_control as usize);
            if bytes > msg.msg_controllen.saturating_sub(offset) {
                unexpected = true;
                break;
            }
            match (item.cmsg_level, item.cmsg_type) {
                (libc::SOL_SOCKET, libc::SCM_CREDENTIALS)
                    if bytes == size_of::<libc::ucred>() && credential.is_none() =>
                {
                    credential = Some(data.cast::<libc::ucred>().read_unaligned());
                }
                (libc::SOL_SOCKET, libc::SCM_RIGHTS) => {
                    for index in 0..bytes / size_of::<libc::c_int>() {
                        libc::close(data.cast::<libc::c_int>().add(index).read_unaligned());
                    }
                    unexpected = true;
                }
                _ => unexpected = true,
            }
            header = libc::CMSG_NXTHDR(&msg, header);
        }
    }
    if len == 0
        || unexpected
        || msg.msg_flags & (libc::MSG_TRUNC | libc::MSG_CTRUNC) != 0
        || !credential.is_some_and(|c| {
            c.pid > 1 && c.pid as u32 == pid && c.uid == unsafe { libc::geteuid() }
        })
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    frame.truncate(len as usize);
    Ok(frame)
}

#[test]
fn kernel_sender_id_not_the_socket_creator_controls_admission() {
    let (parent, other) = pair().unwrap();
    send(&other, &[1]).unwrap();
    assert!(receive(&parent, std::process::id() + 1).is_err());
}
