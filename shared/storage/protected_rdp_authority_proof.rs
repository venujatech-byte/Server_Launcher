//! Authenticated owner-side review and storage for an exact RDP endpoint.
use super::{
    super::active_payload::{self, Digest as Pin},
    ProtectedProfileSession, ProtectedStartup,
};
use crate::config::SshRemoteHost;
use launcher_core::vault::profile::ProtectedRevision;
use std::{
    collections::btree_map::Entry,
    path::Path,
    time::{Duration, Instant},
};

const REFUSED: &str = "The owned RDP trust review is no longer valid.";
pub(in super::super) const CONFLICT: &str =
    "A different certificate is already trusted at this exact endpoint.";

pub(in super::super) use crate::remote_desktop::rdp::pin_binding::Route;

pub(in super::super) fn endpoint(host: &SshRemoteHost, route: Route) -> Result<Pin, String> {
    crate::remote_desktop::rdp::pin_binding::endpoint(host, route)?
        .try_into()
        .map_err(String::from)
}

// Only the owner can issue this ticket. Network data is represented by the
// already chosen route, not by a path offered by an external child.
pub(crate) struct TrustReview {
    home: std::path::PathBuf,
    id: String,
    route: Route,
    endpoint: Pin,
    fingerprint: Pin,
    replaces: Option<Pin>,
    revision: ProtectedRevision,
    expires: Instant,
}

impl TrustReview {
    pub(in super::super) fn stage(
        owner: &ProtectedStartup,
        home: &Path,
        id: &str,
        actual_route: Route,
        displayed_fingerprint: &str,
    ) -> Result<Self, String> {
        let storage = owner.storage.as_ref().ok_or(REFUSED)?;
        let host = owner
            .config
            .ssh_hosts
            .iter()
            .find(|host| host.id == id)
            .ok_or(REFUSED)?;
        Ok(Self {
            home: home.into(),
            id: id.into(),
            route: actual_route,
            endpoint: endpoint(host, actual_route)?,
            fingerprint: displayed_fingerprint.to_owned().try_into()?,
            replaces: None,
            revision: storage.selected_revision(home)?,
            expires: Instant::now() + Duration::from_secs(90),
        })
    }

    pub(in super::super) fn stage_replacement(
        owner: &ProtectedStartup,
        home: &Path,
        id: &str,
        previous: &str,
        presented: &str,
    ) -> Result<Self, String> {
        Self::stage_replacement_for_route(owner, home, id, Route::Direct, previous, presented)
    }

    pub(in super::super) fn stage_replacement_for_route(
        owner: &ProtectedStartup,
        home: &Path,
        id: &str,
        route: Route,
        previous: &str,
        presented: &str,
    ) -> Result<Self, String> {
        let previous: Pin = previous.to_owned().try_into()?;
        let mut review = Self::stage(owner, home, id, route, presented)?;
        if previous == review.fingerprint {
            return Err(REFUSED.into());
        }
        if owner.authority.rdp_pins.get(&review.endpoint) == Some(&previous) {
            review.replaces = Some(previous);
        } else if matches!(route, Route::Ssh(_)) && !owner.authority.rdp_pins.contains_key(&review.endpoint) {
            let host = owner.config.ssh_hosts.iter().find(|host| host.id == id).ok_or(REFUSED)?;
            let scope = crate::remote_desktop::rdp::pin_binding::legacy_tunnel(host).ok_or(REFUSED)?;
            if owner.authority.rdp_pins.get(&Pin::try_from(scope)?) != Some(&previous) {
                return Err(REFUSED.into());
            }
            // Explicitly approved replacement for this actual route. Keep
            // the old migrated pin as the expected certificate elsewhere.
        } else {
            return Err(REFUSED.into());
        }
        Ok(review)
    }

    // The declared fingerprint must have been confirmed by the operator
    // and checked against the completed, signature-verified TLS handshake.
    // The synthetic tests supply that evidence; there is no production call.
    pub(in super::super) fn confirm(
        self,
        owner: &mut ProtectedStartup,
        home: &Path,
        peer_route: Route,
        confirmed: &str,
        peer_fingerprint: &str,
    ) -> Result<(), String> {
        self.confirm_with(
            owner,
            home,
            peer_route,
            confirmed,
            peer_fingerprint,
            ProtectedProfileSession::save,
        )
    }

    pub(in super::super) fn confirm_staged(
        self,
        owner: &mut ProtectedStartup,
        home: &Path,
        claim_write: impl FnOnce() -> bool,
        write: impl FnOnce(ProtectedProfileSession, &[u8]) -> Result<ProtectedProfileSession, String>,
    ) -> Result<(), String> {
        // The one-use approval token refers to this exact TLS-verified fingerprint.
        let fingerprint = String::from(self.fingerprint.clone());
        let route = self.route;
        self.confirm_with_admission(owner, home, route, &fingerprint, &fingerprint,
            claim_write, write)
    }

    // Inject only the existing descriptor writer's outcome in the broker
    // fault fixture. Admission and the real no-clobber path stay the same.
    pub(in super::super) fn confirm_with(
        self,
        owner: &mut ProtectedStartup,
        home: &Path,
        peer_route: Route,
        confirmed: &str,
        peer_fingerprint: &str,
        write: impl FnOnce(ProtectedProfileSession, &[u8]) -> Result<ProtectedProfileSession, String>,
    ) -> Result<(), String> {
        self.confirm_with_admission(owner, home, peer_route, confirmed, peer_fingerprint,
            || true, write)
    }

    fn confirm_with_admission(
        self,
        owner: &mut ProtectedStartup,
        home: &Path,
        peer_route: Route,
        confirmed: &str,
        peer_fingerprint: &str,
        claim_write: impl FnOnce() -> bool,
        write: impl FnOnce(ProtectedProfileSession, &[u8]) -> Result<ProtectedProfileSession, String>,
    ) -> Result<(), String> {
        let storage = owner.storage.as_ref().ok_or(REFUSED)?;
        let host = owner
            .config
            .ssh_hosts
            .iter()
            .find(|host| host.id == self.id)
            .ok_or(REFUSED)?;
        if Instant::now() >= self.expires
            || self.home != home
            || self.route != peer_route
            || endpoint(host, peer_route)? != self.endpoint
            || !storage.selected_revision(home)?.matches(&self.revision)
            || Pin::try_from(confirmed.to_owned())? != self.fingerprint
            || Pin::try_from(peer_fingerprint.to_owned())? != self.fingerprint
        {
            return Err(REFUSED.into());
        }
        let active_payload::ActivePayload {
            settings,
            mut authority,
        } = active_payload::decode(&storage.backup_payload()?)?;
        if authority != owner.authority {
            return Err(REFUSED.into());
        }
        match (authority.rdp_pins.entry(self.endpoint), self.replaces) {
            (Entry::Occupied(mut slot), Some(previous)) if slot.get() == &previous => {
                slot.insert(self.fingerprint);
            }
            (Entry::Occupied(slot), None) if slot.get() == &self.fingerprint => return Ok(()),
            (Entry::Vacant(slot), None) => {
                slot.insert(self.fingerprint);
            }
            _ => return Err(CONFLICT.into()),
        }
        let amended = active_payload::encode(&settings, &authority)?;
        // Read-only admission above can take time. Do not take or retire the
        // live storage session if the broker lapsed before we claim the write.
        if Instant::now() >= self.expires || !claim_write() {
            return Err(REFUSED.into());
        }
        // Any ambiguous outcome retires the original storage session. Never
        // send a success reply until the owned writer acknowledges durability.
        let storage = owner.storage.take().ok_or(REFUSED)?;
        owner.suspend_runtime_credentials();
        let saved = write(storage, &amended)?;
        if saved.backup_payload()?.as_slice() != amended.as_slice() {
            return Err("The saved RDP pin could not be verified after reopening the vault.".into());
        }
        saved.selected_revision(home)?;
        owner.storage = Some(saved);
        owner.authority = authority;
        owner.resume_runtime_credentials();
        Ok(())
    }
}
