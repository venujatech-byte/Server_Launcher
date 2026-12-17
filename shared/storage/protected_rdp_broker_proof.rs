//! Disposable end-to-end proof of the verifier's app-owned pin operations.
//! Not a viewer entry point or a claim about production worker ownership.
use super::{
    super::active_payload::Digest as Pin,
    protected_rdp_authority_proof::{endpoint, Route, TrustReview},
    ProtectedProfileSession, ProtectedStartup,
};
use launcher_core::vault::profile::ProtectedRevision;
use std::{
    io,
    os::unix::net::UnixDatagram,
    path::{Path, PathBuf},
    process::Child,
};

#[path = "protected_rdp_broker_socket.rs"]
pub(in super::super) mod wire;

pub(in super::super) use wire::ClientPins as ChildPins;
use wire::{checked_hash, DENIED, LOOKUP, MISSING, PIN, REMEMBER, SAVED};

fn refused() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "Protected RDP trust is unavailable.",
    )
}

pub(in super::super) struct OwnedBroker {
    child: Child,
    socket: UnixDatagram,
    id: String,
    home: PathBuf,
    endpoint: Pin,
    revision: ProtectedRevision,
    phase: Phase,
}

#[derive(PartialEq, Eq)]
enum Phase {
    Lookup,
    Vacancy,
    Review,
    Closed,
}

pub(in super::super) struct PendingPin {
    child: u32,
    review: TrustReview,
    pub(in super::super) shown: String,
}

impl OwnedBroker {
    pub(in super::super) fn start(
        owner: &ProtectedStartup,
        home: &Path,
        id: &str,
        spawn: impl FnOnce(UnixDatagram) -> io::Result<Child>,
    ) -> io::Result<Self> {
        let storage = owner.storage.as_ref().ok_or_else(refused)?;
        let host = owner
            .config
            .ssh_hosts
            .iter()
            .find(|host| host.id == id)
            .ok_or_else(refused)?;
        let configured = endpoint(host, Route::Direct).map_err(|_| refused())?;
        // This already checked profile supplies the scoped settings, not
        // an argument/path passed by the child. It confers no saved auth.
        owner.credential_free_viewer_frame(
            id,
            crate::remote_desktop::credentials::DesktopProtocol::Rdp,
        )?;
        let revision = storage.selected_revision(home).map_err(|_| refused())?;
        let (socket, peer) = wire::pair()?;
        let mut broker = Self {
            child: spawn(peer)?,
            socket,
            home: home.into(),
            id: id.into(),
            endpoint: configured,
            revision,
            phase: Phase::Lookup,
        };
        broker.check(owner)?;
        Ok(broker)
    }

    fn check(&mut self, owner: &ProtectedStartup) -> io::Result<()> {
        let storage = owner.storage.as_ref().ok_or_else(refused)?;
        let host = owner
            .config
            .ssh_hosts
            .iter()
            .find(|h| h.id == self.id)
            .ok_or_else(refused)?;
        if self.child.try_wait()?.is_some()
            || !storage
                .selected_revision(&self.home)
                .map_err(|_| refused())?
                .matches(&self.revision)
            || endpoint(host, Route::Direct).map_err(|_| refused())? != self.endpoint
        {
            return Err(refused());
        }
        Ok(())
    }

    pub(in super::super) fn lookup(&mut self, owner: &ProtectedStartup) -> io::Result<()> {
        if self.phase != Phase::Lookup {
            return Err(refused());
        }
        self.phase = Phase::Closed;
        let frame = wire::receive(&self.socket, self.child.id())?;
        let checked = (|| {
            let [LOOKUP, route @ ..] = frame.as_slice() else {
                return Err(refused());
            };
            if checked_hash(route)? != String::from(self.endpoint.clone()) {
                return Err(refused());
            }
            self.check(owner)
        })();
        if let Err(error) = checked {
            let _ = wire::send(&self.socket, &[DENIED]);
            return Err(error);
        }
        match owner.authority.rdp_pins.get(&self.endpoint) {
            None => {
                wire::send(&self.socket, &[MISSING])?;
                self.phase = Phase::Vacancy;
                Ok(())
            }
            Some(pin) => {
                let mut reply = vec![PIN];
                let digest: String = pin.clone().into();
                reply.extend_from_slice(digest.as_bytes());
                wire::send(&self.socket, &reply)
            }
        }
    }

    pub(in super::super) fn pending(&mut self, owner: &ProtectedStartup) -> io::Result<PendingPin> {
        if self.phase != Phase::Vacancy {
            return Err(refused());
        }
        self.phase = Phase::Closed;
        let request = wire::receive(&self.socket, self.child.id())?;
        let result = (|| {
            self.check(owner)?;
            let [REMEMBER, bytes @ ..] = request.as_slice() else {
                return Err(refused());
            };
            let shown = checked_hash(bytes)?;
            let review = TrustReview::stage(owner, &self.home, &self.id, Route::Direct, &shown)
                .map_err(|_| refused())?;
            Ok(PendingPin {
                child: self.child.id(),
                review,
                shown,
            })
        })();
        if result.is_err() {
            let _ = wire::send(&self.socket, &[DENIED]);
        } else {
            self.phase = Phase::Review;
        }
        result
    }

    pub(in super::super) fn answer(
        &mut self,
        owner: &mut ProtectedStartup,
        pending: PendingPin,
        confirmed: Option<&str>,
        write: impl FnOnce(ProtectedProfileSession, &[u8]) -> Result<ProtectedProfileSession, String>,
    ) -> io::Result<()> {
        if self.phase != Phase::Review || pending.child != self.child.id() {
            return Err(refused());
        }
        self.phase = Phase::Closed;
        let result = (|| {
            self.check(owner)?;
            // The child can request a review, not answer it. Confirmation
            // comes from the owner's independent fingerprint decision.
            let confirmed = confirmed.ok_or_else(refused)?;
            pending
                .review
                .confirm_with(
                    owner,
                    &self.home,
                    Route::Direct,
                    confirmed,
                    &pending.shown,
                    write,
                )
                .map_err(|_| refused())
        })();
        if result.is_ok() {
            // An already committed review need not be undone if the child
            // exited during the write, but no success can reach that child.
            if self.child.try_wait()?.is_some() {
                return Err(refused());
            }
            wire::send(&self.socket, &[SAVED])
        } else {
            let _ = wire::send(&self.socket, &[DENIED]);
            result
        }
    }

    pub(in super::super) fn child(&mut self) -> &mut Child {
        &mut self.child
    }
}

impl Drop for OwnedBroker {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}
