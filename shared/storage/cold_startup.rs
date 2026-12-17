use super::{active_payload::{self, LocalAuthority}, admission};
use crate::config::ConfigFile;
use launcher_core::vault::profile::{
    AutomaticSnapshot, ColdProfile, ConfigRoot, InactiveProfileLease, ProtectedProfileSession, ProtectedRestoreSource,
    ProtectedRollback, ProtectedSnapshotOutcome,
};
use zeroize::Zeroizing;

/// Only the explicitly inactive outcome authorizes the ordinary legacy
/// loader. Unknown storage, missing factors, and invalid protected data do not.
pub(crate) enum ColdStartup {
    Inactive(InactiveProfileLease),
    Blocked(ColdStartupBlock),
    Active(Box<ProtectedStartup>),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ColdStartupBlock {
    Storage,
    UnlockRequired,
    Authentication,
    InvalidSettings,
}

/// The admitted typed payload and its authenticated storage session travel
/// together. A failed storage operation retires this protected app state.
pub(crate) struct ProtectedStartup {
    config: ConfigFile,
    authority: LocalAuthority,
    storage: Option<ProtectedProfileSession>,
    snapshot: ProtectedSnapshotOutcome,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ProtectedSaveFailure {
    InvalidSettings,
    ReopenRequired,
}

#[cfg(all(feature = "protected-startup-lab", debug_assertions))]
pub(crate) struct LabRdpGrant<'a> {
    owner: &'a ProtectedProfileSession,
    home: &'a std::path::Path,
    trust: LabRdpTrust,
    frame: Zeroizing<Vec<u8>>,
}

#[cfg(all(feature = "protected-startup-lab", debug_assertions))]
impl LabRdpGrant<'_> {
    pub(crate) fn handoff<T>(self, spawn: impl FnOnce(Zeroizing<Vec<u8>>) -> std::io::Result<T>) -> std::io::Result<(T, LabRdpTrust)> {
        if !self.owner.selected_revision(self.home).map_err(std::io::Error::other)?.matches(&self.trust.revision) {
            return Err(std::io::Error::other("The protected lab settings changed before viewer launch."));
        }
        Ok((spawn(self.frame)?, self.trust))
    }
}

impl ProtectedStartup {
    pub(crate) fn direct_rdp_launch(
        &self,
        home: &std::path::Path,
        requested: &crate::config::SshRemoteHost,
        preferences: &crate::config::RemoteDesktopSettings,
    ) -> std::io::Result<crate::remote_desktop::session::protected_direct::Launch> {
        use crate::remote_desktop::{credentials::DesktopProtocol, session::protected_direct::{self, Binding, Launch}};
        let refuse = || std::io::Error::other("Protected direct RDP needs the exact saved, unlocked host profile.");
        let owner = self.storage.as_ref().ok_or_else(refuse)?;
        if self.config.remote_desktop != *preferences || !self.config.ssh_hosts.iter().any(|saved| saved == requested) {
            return Err(refuse());
        }
        let scope = protected_direct::scope(requested)?;
        let revision = owner.selected_revision(home).map_err(std::io::Error::other)?;
        let binding = Binding { id: requested.id.clone(), home: home.into(), revision, scope, observed_pin: None, review: None };
        // Read only this encrypted authority; a legacy pin or ambient
        // credential reference cannot make an otherwise unavailable route valid.
        self.direct_rdp_pin(&binding).ok_or_else(refuse)?;
        let frame = self.credential_free_viewer_frame(&requested.id, DesktopProtocol::Rdp)?;
        Ok(Launch { binding, frame })
    }

    fn direct_rdp_pin(&self, binding: &crate::remote_desktop::session::protected_direct::Binding) -> Option<Option<String>> {
        use crate::remote_desktop::session::protected_direct;
        let storage = self.storage.as_ref()?;
        let host = self.config.ssh_hosts.iter().find(|h| h.id == binding.id)?;
        if !storage.selected_revision(&binding.home).ok()?.matches(&binding.revision)
            || protected_direct::scope(host).ok()? != binding.scope {
            return None;
        }
        let scope = active_payload::Digest::try_from(binding.scope.clone()).ok()?;
        Some(self.authority.rdp_pins.get(&scope).cloned().map(Into::into))
    }

    pub(crate) fn serve_direct_rdp_review(
        &mut self,
        binding: &mut crate::remote_desktop::session::protected_direct::Binding,
        request: crate::remote_desktop::session::protected_direct::PinRequest,
        admission: crate::remote_desktop::session::protected_direct::RequestAdmission,
    ) -> crate::remote_desktop::session::protected_direct::PinReply {
        use crate::remote_desktop::session::protected_direct::{Approval, PinReply, PinRequest};
        use protected_rdp_authority_proof::{Route, TrustReview};

        let observed = binding.observed_pin.take();
        let review = binding.review.take();
        // Cancel never reads or writes storage, including after expiry.
        if let PinRequest::Cancel(ticket) = request {
            return if review.is_some_and(|(expected, _)| expected == ticket) { PinReply::Cancelled } else { PinReply::Denied };
        }
        let Some(current) = self.direct_rdp_pin(binding) else { return PinReply::Denied };
        match request {
            PinRequest::Lookup(scope) if scope == binding.scope => {
                binding.observed_pin = Some(current.clone());
                current.map_or(PinReply::Missing, PinReply::Stored)
            }
            stage @ (PinRequest::Stage(_) | PinRequest::Replace { .. })
                if observed.as_ref() == Some(&current) =>
            {
                let plan = match (stage, current.as_deref()) {
                    (PinRequest::Stage(fingerprint), None) =>
                        TrustReview::stage(self, &binding.home, &binding.id, Route::Direct, &fingerprint),
                    (PinRequest::Replace { previous, presented }, Some(saved))
                        if previous == saved && presented != saved =>
                        TrustReview::stage_replacement(self, &binding.home, &binding.id, &previous, &presented),
                    _ => return PinReply::Denied,
                };
                let Ok(plan) = plan else { return PinReply::Denied };
                let mut ticket: Approval = [0; 16];
                if getrandom::fill(&mut ticket).is_err() { return PinReply::Denied; }
                binding.review = Some((ticket, plan));
                PinReply::Staged(ticket)
            }
            PinRequest::Confirm(ticket) => {
                let Some((expected, plan)) = review else { return PinReply::Denied };
                if expected != ticket { return PinReply::Denied; }
                let write = |storage: ProtectedProfileSession, data: &[u8]| {
                    #[cfg(all(feature = "protected-startup-lab", debug_assertions))]
                    if crate::remote_desktop::rdp::launch_fixture::active()
                        && std::env::var("SL_DIRECT_FIXTURE_CASE").is_ok_and(|case| matches!(case.as_str(), "save-failed" | "replace-save-failed")) {
                        return Err("Disposable encrypted write was refused.".into());
                    }
                    storage.save(data)
                };
                if plan.confirm_staged(self, &binding.home, || admission.claim_write(), write).is_err() { return PinReply::Denied; }
                let Some(revision) = self.storage.as_ref().and_then(|storage| storage.selected_revision(&binding.home).ok()) else { return PinReply::Denied };
                // This explicitly reviewed child may use the new generation.
                // Other sessions still hold their old authority.
                binding.revision = revision;
                PinReply::Saved
            }
            _ => PinReply::Denied,
        }
    }

    pub(crate) fn config(&self) -> Option<&ConfigFile> {
        self.storage.as_ref().map(|_| &self.config)
    }

    pub(crate) fn into_parts(
        self,
    ) -> Result<(ConfigFile, ProtectedProfileSession), ProtectedSaveFailure> {
        self.storage
            .map(|storage| (self.config, storage))
            .ok_or(ProtectedSaveFailure::ReopenRequired)
    }

    /// Compare the actual runtime snapshot, including unknown fields, with
    /// the exact acknowledged, authenticated generation. This never saves.
    pub(crate) fn can_close(&self, home: &std::path::Path, snapshot: &ConfigFile) -> bool {
        let (Some(storage), Ok((_, payload))) = (&self.storage, self.encode_candidate(snapshot)) else {
            return false;
        };
        storage.confirms_saved_settings(home, &payload).is_ok()
    }

    /// Prepare one inherited selection from the authenticated owner's
    /// settings. This stays unrouted until protected child lifetime and
    /// metadata paths are explicitly managed by the parent.
    pub(crate) fn credential_free_viewer_frame(
        &self,
        id: &str,
        protocol: crate::remote_desktop::credentials::DesktopProtocol,
    ) -> std::io::Result<Zeroizing<Vec<u8>>> {
        let config = self.config().ok_or_else(|| {
            std::io::Error::other("Reopen protected settings before starting a desktop viewer.")
        })?;
        let host = config
            .ssh_hosts
            .iter()
            .find(|host| host.id == id)
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "The selected protected desktop is unavailable.",
                )
            })?;
        crate::remote_desktop::session::bootstrap::encode_protected_credential_free(
            host,
            protocol,
            &config.remote_desktop,
        )
    }

    #[cfg(all(feature = "protected-startup-lab", debug_assertions))]
    pub(crate) fn lab_rdp_grant<'a>(
        &'a self,
        home: &'a std::path::Path,
        requested: &crate::config::SshRemoteHost,
        preferences: &crate::config::RemoteDesktopSettings,
    ) -> std::io::Result<LabRdpGrant<'a>> {
        use crate::remote_desktop::{credentials::DesktopProtocol, session::lab_owner};
        let owner = self.storage.as_ref().ok_or_else(|| std::io::Error::other("No authenticated lab profile."))?;
        if !lab_owner::admits(requested) || !self.config.ssh_hosts.iter().any(|host| host == requested)
            || self.config.remote_desktop != *preferences
        {
            return Err(std::io::Error::other("The selected desktop is not the saved direct RDP lab fixture."));
        }
        let revision = owner.selected_revision(home).map_err(std::io::Error::other)?;
        let frame = self.credential_free_viewer_frame(&requested.id, DesktopProtocol::Rdp)?;
        Ok(LabRdpGrant { owner, home, trust: LabRdpTrust::new(home, requested, revision)?, frame })
    }

    pub(crate) fn last_snapshot_outcome(&self) -> ProtectedSnapshotOutcome {
        self.snapshot
    }

    pub(crate) fn save(&mut self, candidate: &ConfigFile) -> Result<(), ProtectedSaveFailure> {
        use ProtectedSaveFailure::ReopenRequired;
        if self.storage.is_none() {
            return Err(ReopenRequired);
        }
        let (admitted, payload) = self.encode_candidate(candidate)?;
        let storage = self.storage.take().ok_or(ReopenRequired)?;
        let (storage, outcome) = storage.save_with_snapshot(&payload).map_err(|_| ReopenRequired)?;
        self.storage = Some(storage);
        // A throttled save did not retry a failed cleanup. Keep its warning
        // until a subsequent snapshot actually verifies retention.
        use ProtectedSnapshotOutcome::{NotDue, WrittenRotationIncomplete};
        if (self.snapshot, outcome) != (WrittenRotationIncomplete, NotDue) {
            self.snapshot = outcome;
        }
        self.config = admitted;
        Ok(())
    }

    pub(super) fn export_saved_backup(
        &self,
        path: &std::path::Path,
        password: &str,
    ) -> Result<(), String> {
        let storage = self.storage.as_ref().ok_or("Reopen the protected vault before exporting.")?;
        let saved = active_payload::decode(&storage.backup_payload()?)?;
        super::write_verified_backup(path, password, &admission::encode(&saved.settings)?)
    }

    pub(crate) fn automatic_snapshots(&self) -> Result<Vec<AutomaticSnapshot>, String> {
        self.storage
            .as_ref()
            .ok_or("Reopen the protected vault before restoring.")?
            .automatic_snapshots()
            .map_err(|_| "Could not verify automatic backups. Reopen the vault or select a separate file.".into())
    }

    pub(super) fn authenticate_automatic_snapshot(
        &self,
        selected: &AutomaticSnapshot,
    ) -> Result<ProtectedRestoreSource, String> {
        selected.authenticate(self.storage.as_ref().ok_or("Reopen the protected vault before restoring.")?)
    }

    pub(super) fn apply_reviewed_restore(
        &mut self,
        candidate: &ConfigFile,
        reviewed: &[u8],
        source: &ProtectedRestoreSource,
        rollback_id: [u8; 16],
    ) -> Result<ProtectedRollback, RestoreWriteFailure> {
        let (admitted, payload) = self.encode_candidate(candidate).map_err(|_| {
            RestoreWriteFailure::Refused("The reviewed settings are invalid.".into())
        })?;
        if payload.as_slice() != reviewed {
            return Err(RestoreWriteFailure::Refused(
                "Restore no longer matches its review.".into(),
            ));
        }
        let storage = self.storage.as_ref().ok_or_else(|| {
            RestoreWriteFailure::Refused("Reopen the protected vault before restoring.".into())
        })?;
        let rollback = storage
            .prepare_restore_rollback(source, rollback_id)
            .map_err(RestoreWriteFailure::Refused)?;
        let storage = self
            .storage
            .take()
            .ok_or_else(|| RestoreWriteFailure::Unconfirmed {
                rollback_name: rollback.file_name().to_string_lossy().into_owned(),
            })?;
        self.storage = Some(
            storage
                .restore_with_rollback(&payload, source, &rollback)
                .map_err(|_| RestoreWriteFailure::Unconfirmed {
                    rollback_name: rollback.file_name().to_string_lossy().into_owned(),
                })?,
        );
        self.config = admitted;
        Ok(rollback)
    }

    pub(super) fn encode_candidate(
        &self,
        candidate: &ConfigFile,
    ) -> Result<(ConfigFile, Zeroizing<Vec<u8>>), ProtectedSaveFailure> {
        use ProtectedSaveFailure::InvalidSettings;
        // Inline SSH passwords deliberately do not serialize. Refuse them
        // before serialization rather than accepting a silently lossy save.
        if candidate.ssh_hosts.iter().any(|host| !host.password.is_empty()) {
            return Err(InvalidSettings);
        }
        let encoded = Zeroizing::new(serde_json::to_vec(candidate).map_err(|_| InvalidSettings)?);
        let admitted = admission::admit_for_runtime(&encoded).map_err(|_| InvalidSettings)?;
        let payload = active_payload::encode(&admitted, &self.authority)
            .map_err(|_| InvalidSettings)?;
        Ok((admitted.config, payload))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RestoreWriteFailure {
    Refused(String),
    /// The rollback was durably verified; the active result must be reopened.
    Unconfirmed {
        rollback_name: String,
    },
}

impl ColdStartup {
    /// Call before constructing LauncherApp or touching any ambient settings.
    /// Once a per-user root is selected, admission failure is never legacy.
    pub(crate) fn admit(root: &ConfigRoot, password: Option<&str>) -> Self {
        let startup = Self::from_profile(root.cold_profile(), password);
        // Authentication and DTO validation may take time. Do not return a
        // session (or a legacy lease) if the selected path now names another
        // root or has become unsafe. The returned session owns its leases.
        if root.recheck().is_err() {
            Self::Blocked(ColdStartupBlock::Storage)
        } else {
            startup
        }
    }

    fn from_profile(profile: std::io::Result<ColdProfile>, password: Option<&str>) -> Self {
        let storage = match profile {
            Ok(ColdProfile::Inactive(lease)) => return Self::Inactive(lease),
            Ok(ColdProfile::Protected(lease)) => lease,
            Err(_) => return Self::Blocked(ColdStartupBlock::Storage),
        };
        let Some(password) = password else {
            return Self::Blocked(ColdStartupBlock::UnlockRequired);
        };
        let (storage, data) = match storage.unlock(password) {
            Ok(open) => open,
            Err(_) => return Self::Blocked(ColdStartupBlock::Authentication),
        };
        match active_payload::decode(&data) {
            Ok(payload) => Self::Active(Box::new(ProtectedStartup {
                config: payload.settings.config,
                authority: payload.authority,
                storage: Some(storage),
                snapshot: ProtectedSnapshotOutcome::NotDue,
            })),
            Err(_) => Self::Blocked(ColdStartupBlock::InvalidSettings),
        }
    }
}

pub(super) fn admitted_config(authenticated: &[u8]) -> Result<ConfigFile, String> {
    Ok(active_payload::decode(authenticated)?.settings.config)
}

#[path = "protected_factors.rs"]
mod protected_factors;

#[path = "protected_rdp_authority_proof.rs"]
pub(super) mod protected_rdp_authority_proof;
pub(crate) use protected_rdp_authority_proof::TrustReview as ProtectedPinReview;

#[cfg(test)]
#[path = "protected_rdp_broker_proof.rs"]
pub(super) mod protected_rdp_broker_proof;

#[cfg(all(feature = "protected-startup-lab", debug_assertions))]
#[path = "protected_rdp_lab_owner.rs"]
mod protected_rdp_lab_owner;
#[cfg(all(feature = "protected-startup-lab", debug_assertions))]
pub(crate) use protected_rdp_lab_owner::{LabRdpTrust, LabTrustApproval};
