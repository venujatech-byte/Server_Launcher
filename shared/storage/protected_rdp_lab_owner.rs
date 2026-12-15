//! The disposable lab dispatch borrows the real active owner for each review.
use super::{
    protected_rdp_authority_proof::{endpoint, Route, TrustReview},
    ProtectedProfileSession, ProtectedStartup,
};
use crate::{
    config::SshRemoteHost,
    remote_desktop::session::lab_owner::{PinReply, PinRequest},
};
use launcher_core::vault::profile::ProtectedRevision;
use std::{
    io,
    path::{Path, PathBuf},
};

pub(crate) enum LabTrustApproval {
    Deny,
    Confirm(String),
    FaultAfterConfirmation(String),
}

#[derive(PartialEq, Eq)]
enum Phase {
    Lookup,
    Vacant,
    Closed,
}

pub(crate) struct LabRdpTrust {
    home: PathBuf,
    id: String,
    scope: super::active_payload::Digest,
    phase: Phase,
    pub(super) revision: ProtectedRevision,
}

impl LabRdpTrust {
    pub(super) fn new(
        home: &Path,
        host: &SshRemoteHost,
        revision: ProtectedRevision,
    ) -> io::Result<Self> {
        Ok(Self {
            home: home.into(),
            id: host.id.clone(),
            scope: endpoint(host, Route::Direct).map_err(io::Error::other)?,
            phase: Phase::Lookup,
            revision,
        })
    }

    pub(crate) fn respond(
        &mut self,
        owner: &mut ProtectedStartup,
        request: PinRequest,
        review: impl FnOnce(&mut ProtectedStartup, &str) -> LabTrustApproval,
    ) -> PinReply {
        let phase = std::mem::replace(&mut self.phase, Phase::Closed);
        let Some(storage) = owner.storage.as_ref() else {
            return PinReply::Denied;
        };
        let Some(host) = owner.config.ssh_hosts.iter().find(|h| h.id == self.id) else {
            return PinReply::Denied;
        };
        if !storage
            .selected_revision(&self.home)
            .is_ok_and(|revision| revision.matches(&self.revision))
            || endpoint(host, Route::Direct).ok().as_ref() != Some(&self.scope)
        {
            return PinReply::Denied;
        }
        match request {
            PinRequest::Lookup(selected)
                if phase == Phase::Lookup && String::from(self.scope.clone()) == selected =>
            {
                if let Some(pin) = owner.authority.rdp_pins.get(&self.scope) {
                    PinReply::Stored(pin.clone().into())
                } else {
                    self.phase = Phase::Vacant;
                    PinReply::Missing
                }
            }
            PinRequest::Remember(shown) if phase == Phase::Vacant => {
                let Ok(ticket) =
                    TrustReview::stage(owner, &self.home, &self.id, Route::Direct, &shown)
                else {
                    return PinReply::Denied;
                };
                let result = match review(owner, &shown) {
                    LabTrustApproval::Deny => return PinReply::Denied,
                    LabTrustApproval::Confirm(confirmed) => {
                        ticket.confirm(owner, &self.home, Route::Direct, &confirmed, &shown)
                    }
                    LabTrustApproval::FaultAfterConfirmation(confirmed) => ticket.confirm_with(
                        owner,
                        &self.home,
                        Route::Direct,
                        &confirmed,
                        &shown,
                        |_, _| Err("Synthetic durable writer refusal.".into()),
                    ),
                };
                if result.is_ok() {
                    PinReply::Saved
                } else {
                    PinReply::Denied
                }
            }
            _ => PinReply::Denied,
        }
    }
}

impl ProtectedStartup {
    pub(crate) fn seed_direct_runtime_fixture_pin(&mut self, home: &std::path::Path, host: &SshRemoteHost, pin: &str) -> Result<(), String> {
        use crate::remote_desktop::rdp::launch_fixture as fixture;
        if !fixture::active() || host.id != fixture::ID || host.host != fixture::NAME {
            return Err("The synthetic protected direct profile is not selected.".into());
        }
        TrustReview::stage(self, home, &host.id, Route::Direct, pin)?
            .confirm(self, home, Route::Direct, pin, pin)
    }

    pub(crate) fn lab_saved_rdp_pin(&self, host: &SshRemoteHost) -> Option<String> {
        self.storage.as_ref()?;
        self.authority
            .rdp_pins
            .get(&endpoint(host, Route::Direct).ok()?)
            .cloned()
            .map(Into::into)
    }
}
