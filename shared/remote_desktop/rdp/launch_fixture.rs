//! Debug lab only: the normal RDP connector uses an unnamed Unix pair and
//! stops at the real post-verification boundary before opening CredSSP.
use super::{
    connector, io,
    tunnel::{DesktopStream, InputSocket},
    Duration, Read, SocketAddr, Write,
};
use crate::remote_desktop::trust::fixture_key::{LEAF, TEST_KEY};
use base64::{engine::general_purpose::STANDARD, Engine};
use ironrdp::{
    core::{decode, encode_vec},
    pdu::{
        nego::{ConnectionConfirm, ConnectionRequest, ResponseFlags, SecurityProtocol},
        x224::X224,
    },
};
use rustls::{
    pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer},
    ServerConfig, ServerConnection, StreamOwned,
};
use sha2::{Digest, Sha256};
use std::{
    os::{
        fd::{FromRawFd, OwnedFd},
        unix::net::UnixStream,
    },
    sync::{Arc, Mutex},
};

pub(crate) const ID: &str = "direct-runtime-lab";
pub(crate) const NAME: &str = "certificate.invalid";
pub(crate) const MARKER: &str = "SL_DIRECT_FIXTURE:";
pub(crate) const INERT: &str = "inert-local-witness";
pub(crate) const STOP: &str = "Disposable RDP viewer stopped before login.";
const DISPLAY_FD: &str = "SL_DIRECT_FIXTURE_VIEWER_DISPLAY_FD";
static CHILD_DISPLAY: Mutex<Option<UnixStream>> = Mutex::new(None);

pub(crate) fn active() -> bool {
    std::env::var_os("SERVER_LAUNCHER_LAB_CASE").is_some_and(|case| case == "viewer-direct-runtime")
}

pub(crate) fn reserve_child_display() -> io::Result<()> {
    let missing = || io::Error::other("Missing anonymous viewer fixture display.");
    let fd = std::env::var(DISPLAY_FD)
        .ok()
        .and_then(|text| text.parse::<libc::c_int>().ok())
        .filter(|fd| *fd >= 3)
        .ok_or_else(missing)?;
    if !active()
        || std::env::var("WAYLAND_SOCKET")
            .ok()
            .and_then(|text| text.parse::<libc::c_int>().ok())
            == Some(fd)
    {
        return Err(missing());
    }
    std::env::remove_var(DISPLAY_FD);
    // SAFETY: this debug fixture takes ownership of the one explicitly
    // inherited, still-open descriptor; it is not the parent's display.
    let stream = unsafe {
        let old = libc::fcntl(fd, libc::F_GETFD);
        if old < 0 || libc::fcntl(fd, libc::F_SETFD, old | libc::FD_CLOEXEC) < 0 {
            return Err(missing());
        }
        let owned = OwnedFd::from_raw_fd(fd);
        let mut kind: libc::c_int = 0;
        let mut size = std::mem::size_of_val(&kind) as libc::socklen_t;
        if libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_TYPE,
            (&mut kind as *mut libc::c_int).cast(),
            &mut size,
        ) != 0
            || kind != libc::SOCK_STREAM
            || size as usize != std::mem::size_of_val(&kind)
        {
            return Err(missing());
        }
        UnixStream::from(owned)
    };
    if !stream.local_addr()?.is_unnamed() || !stream.peer_addr()?.is_unnamed() {
        return Err(missing());
    }
    let mut slot = CHILD_DISPLAY.lock().map_err(|_| missing())?;
    if slot.is_some() {
        return Err(missing());
    }
    *slot = Some(stream);
    Ok(())
}

pub(crate) fn take_child_display(id: &str) -> io::Result<Option<UnixStream>> {
    if !active() {
        return Ok(None);
    }
    if id != ID {
        return Err(io::Error::other(
            "Wrong protected viewer fixture selection.",
        ));
    }
    CHILD_DISPLAY
        .lock()
        .ok()
        .and_then(|mut slot| slot.take())
        .map(Some)
        .ok_or_else(|| {
            io::Error::other("The anonymous viewer fixture display was already consumed.")
        })
}

pub(crate) fn release_unused_child_display() {
    if let Ok(mut slot) = CHILD_DISPLAY.lock() {
        drop(slot.take());
    }
}
pub(crate) fn event(tag: &str) {
    println!("{MARKER}{tag}");
}
pub(crate) fn previous_fingerprint() -> String {
    "a".repeat(64)
}

pub(crate) fn fingerprint() -> String {
    format!(
        "{:x}",
        Sha256::digest(STANDARD.decode(LEAF).expect("fixture DER"))
    )
}

pub(super) fn stop_before_credssp(config: &connector::Config) -> io::Result<()> {
    if matches!(&config.credentials, connector::Credentials::UsernamePassword { username, password }
        if username == "fixture-account" && password == INERT)
        && config.domain.as_deref() == Some("fixture-domain")
    {
        event("gate");
        Err(io::Error::other(STOP))
    } else {
        event("failure");
        Err(io::Error::other(
            "Unexpected disposable RDP login configuration.",
        ))
    }
}

struct Anonymous(UnixStream);
impl Read for Anonymous {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.0.read(bytes)
    }
}
impl Write for Anonymous {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl DesktopStream for Anonymous {
    fn input_socket(&self) -> io::Result<Box<dyn InputSocket>> {
        Err(io::Error::other(
            "No desktop input is available in this fixture.",
        ))
    }
    fn set_read_timeout(&self, limit: Duration) -> io::Result<()> {
        self.0.set_read_timeout(Some(limit))
    }
}

pub(super) fn dial(hostname: &str, port: u16) -> io::Result<(Box<dyn DesktopStream>, SocketAddr)> {
    if hostname != NAME || port != 3389 {
        return Err(io::Error::other(
            "The disposable RDP endpoint was not selected.",
        ));
    }
    let (client, peer) = UnixStream::pair()?;
    for end in [&client, &peer] {
        end.set_read_timeout(Some(Duration::from_secs(5)))?;
        end.set_write_timeout(Some(Duration::from_secs(5)))?;
    }
    event("dial");
    std::thread::spawn(move || {
        if serve(peer).is_err() {
            event("failure");
        }
    });
    Ok((
        Box::new(Anonymous(client)),
        SocketAddr::from(([127, 0, 0, 1], 0)),
    ))
}

fn serve(mut peer: UnixStream) -> io::Result<()> {
    let mut prefix = [0u8; 4];
    peer.read_exact(&mut prefix)?;
    let size = usize::from(u16::from_be_bytes([prefix[2], prefix[3]]));
    if !(4..=1024).contains(&size) {
        return Err(io::Error::other("Invalid fixture negotiation length."));
    }
    let mut message = vec![0u8; size];
    message[..4].copy_from_slice(&prefix);
    peer.read_exact(&mut message[4..])?;
    let request: X224<ConnectionRequest> = decode(&message).map_err(io::Error::other)?;
    if request.0.nego_data.is_some()
        || [b"fixture-domain".as_slice(), INERT.as_bytes()]
            .into_iter()
            .any(|text| message.windows(text.len()).any(|bytes| bytes == text))
    {
        return Err(io::Error::other(
            "The anonymous negotiation exposed an account.",
        ));
    }
    let reply = encode_vec(&X224(ConnectionConfirm::Response {
        flags: ResponseFlags::empty(),
        protocol: SecurityProtocol::HYBRID,
    }))
    .map_err(io::Error::other)?;
    peer.write_all(&reply)?;
    let server =
        ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(io::Error::other)?
            .with_no_client_auth()
            .with_single_cert(
                vec![STANDARD.decode(LEAF).map_err(io::Error::other)?.into()],
                PrivateKeyDer::from(PrivatePkcs8KeyDer::from(
                    STANDARD.decode(TEST_KEY).map_err(io::Error::other)?,
                )),
            )
            .map_err(io::Error::other)?;
    let server = ServerConnection::new(Arc::new(server)).map_err(io::Error::other)?;
    // Invalid pins and withdrawn owner authority may close during TLS.
    // A positive application byte is never acceptable in this fixture.
    if matches!(StreamOwned::new(server, peer).read(&mut [0]), Ok(n) if n > 0) {
        return Err(io::Error::other("Unexpected post-TLS application bytes."));
    }
    event("peer-closed");
    Ok(())
}
