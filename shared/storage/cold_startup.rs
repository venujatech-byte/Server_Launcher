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
    runtime_credentials: bool,
}

impl Drop for ProtectedStartup {
    fn drop(&mut self) {
        self.suspend_runtime_credentials();
    }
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
    pub(crate) fn enable_runtime_credentials(&mut self) {
        self.runtime_credentials = true;
        self.resume_runtime_credentials();
    }

    pub(super) fn suspend_runtime_credentials(&self) {
        if self.runtime_credentials {
            crate::ssh_credentials::retire_protected();
        }
    }

    pub(super) fn resume_runtime_credentials(&self) {
        if self.runtime_credentials && self.storage.is_some() {
            crate::ssh_credentials::activate_protected(&self.config.ssh_hosts);
        }
    }

    pub(crate) fn direct_rdp_launch(
        &self,
        home: &std::path::Path,
        requested: &crate::config::SshRemoteHost,
        preferences: &crate::config::RemoteDesktopSettings,
    ) -> std::io::Result<crate::remote_desktop::session::protected_direct::Launch> {
        self.desktop_launch(home, requested, preferences, crate::remote_desktop::credentials::DesktopProtocol::Rdp, None)
    }

    pub(crate) fn desktop_launch(
        &self,
        home: &std::path::Path,
        requested: &crate::config::SshRemoteHost,
        preferences: &crate::config::RemoteDesktopSettings,
        protocol: crate::remote_desktop::credentials::DesktopProtocol,
        target: Option<std::net::IpAddr>,
    ) -> std::io::Result<crate::remote_desktop::session::protected_direct::Launch> {
        use crate::remote_desktop::session::{bootstrap, protected_direct::{self, Binding, Launch}};
        let refuse = || std::io::Error::other("Protected direct RDP needs the exact saved, unlocked host profile.");
        let owner = self.storage.as_ref().ok_or_else(refuse)?;
        if self.config.remote_desktop != *preferences || !self.config.ssh_hosts.iter().any(|saved| saved == requested) {
            return Err(refuse());
        }
        let scope = protected_direct::route_scope(requested, protocol, target)?;
        let revision = owner.selected_revision(home).map_err(std::io::Error::other)?;
        let binding = Binding { id: requested.id.clone(), home: home.into(), revision, scope, protocol, target, observed_pin: None, review: None };
        // Read only this encrypted authority; a legacy pin or ambient
        // credential reference cannot make an otherwise unavailable route valid.
        self.direct_rdp_pin(&binding).ok_or_else(refuse)?;
        let frame = bootstrap::encode_protected_owner(requested, protocol, preferences)?;
        Ok(Launch { binding, frame })
    }

    fn direct_rdp_pin(&self, binding: &crate::remote_desktop::session::protected_direct::Binding) -> Option<Option<String>> {
        use crate::remote_desktop::session::protected_direct;
        let storage = self.storage.as_ref()?;
        let host = self.config.ssh_hosts.iter().find(|h| h.id == binding.id)?;
        if !storage.selected_revision(&binding.home).ok()?.matches(&binding.revision)
            || protected_direct::route_scope(host, binding.protocol, binding.target).ok()? != binding.scope {
            return None;
        }
        let scope = active_payload::Digest::try_from(binding.scope.clone()).ok()?;
        let pin = self.authority.rdp_pins.get(&scope).cloned().or_else(|| {
            if binding.protocol != crate::remote_desktop::credentials::DesktopProtocol::Rdp || binding.target.is_none() { return None; }
            let legacy = crate::remote_desktop::rdp::pin_binding::legacy_tunnel(host)?;
            self.authority.rdp_pins.get(&active_payload::Digest::try_from(legacy).ok()?).cloned()
        });
        Some(pin.map(Into::into))
    }

    pub(crate) fn serve_direct_rdp_review(
        &mut self,
        binding: &mut crate::remote_desktop::session::protected_direct::Binding,
        request: crate::remote_desktop::session::protected_direct::PinRequest,
        admission: crate::remote_desktop::session::protected_direct::RequestAdmission,
    ) -> crate::remote_desktop::session::protected_direct::PinReply {
        use crate::remote_desktop::session::protected_direct::{Approval, PinReply, PinRequest};
        use crate::remote_desktop::credentials::{self, DesktopProtocol};
        use protected_rdp_authority_proof::{Route, TrustReview};

        let observed = binding.observed_pin.take();
        let review = binding.review.take();
        // Cancel never reads or writes storage, including after expiry.
        if let PinRequest::Cancel(ticket) = request {
            return if review.is_some_and(|(expected, _)| expected == ticket) { PinReply::Cancelled } else { PinReply::Denied };
        }
        let Some(current) = self.direct_rdp_pin(binding) else { return PinReply::Denied };
        let Some(host) = self.config.ssh_hosts.iter().find(|host| host.id == binding.id) else { return PinReply::Denied };
        let route = binding.target.map_or(Route::Direct, |target| Route::Ssh((target, host.rdp.as_ref().map_or(0, |profile| profile.port)).into()));
        let password = |result: Result<Option<Zeroizing<String>>, String>, current_owner: bool, admission: crate::remote_desktop::session::protected_direct::RequestAdmission| {
            use crate::remote_desktop::session::protected_direct::MAX_PASSWORD;
            if !current_owner || !admission.claim_write() { return PinReply::Denied; }
            match result {
                Ok(Some(secret)) if !secret.is_empty() && secret.len() <= MAX_PASSWORD => PinReply::Password(secret),
                Ok(None) => PinReply::Missing,
                _ => PinReply::Denied,
            }
        };
        match request {
            PinRequest::HasLogin if binding.protocol == DesktopProtocol::Rdp => {
                if host.rdp.as_ref().is_some_and(|p| p.credential_ref.is_some()) { PinReply::Saved } else { PinReply::Missing }
            }
            PinRequest::SshPassword if binding.target.is_some()
                || (binding.protocol == DesktopProtocol::Rdp && host.rdp.as_ref().is_some_and(|profile| profile.audio == crate::remote_desktop::profile::Audio::Ssh))
                || (binding.protocol == DesktopProtocol::Vnc && host.vnc.as_ref().is_some_and(|profile| profile.playback_over_ssh)) => {
                let result = host.credential_ref.as_ref().map(|reference|
                    crate::ssh_credentials::load(reference, &crate::ssh_credentials::binding(host)).map(Zeroizing::new)
                ).transpose();
                password(result, self.direct_rdp_pin(binding).is_some(), admission)
            }
            PinRequest::VncPassword if binding.protocol == DesktopProtocol::Vnc =>
                password(credentials::load_exact(host, DesktopProtocol::Vnc), self.direct_rdp_pin(binding).is_some(), admission),
            PinRequest::Login(pin) if binding.protocol == DesktopProtocol::Rdp
                && current.as_deref() == Some(&pin) && observed.as_ref() == Some(&current) =>
                password(credentials::load_exact(host, DesktopProtocol::Rdp), self.direct_rdp_pin(binding).is_some(), admission),
            PinRequest::Lookup(scope) if binding.protocol == DesktopProtocol::Rdp && scope == binding.scope => {
                binding.observed_pin = Some(current.clone());
                current.map_or(PinReply::Missing, PinReply::Stored)
            }
            stage @ (PinRequest::Stage(_) | PinRequest::Replace { .. })
                if binding.protocol == DesktopProtocol::Rdp && observed.as_ref() == Some(&current) =>
            {
                let plan = match (stage, current.as_deref()) {
                    (PinRequest::Stage(fingerprint), None) =>
                        TrustReview::stage(self, &binding.home, &binding.id, route, &fingerprint),
                    (PinRequest::Replace { previous, presented }, Some(saved))
                        if previous == saved && presented != saved =>
                        TrustReview::stage_replacement_for_route(self, &binding.home, &binding.id, route, &previous, &presented),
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
        mut self,
    ) -> Result<(ConfigFile, ProtectedProfileSession), ProtectedSaveFailure> {
        self.suspend_runtime_credentials();
        self.storage
            .take()
            .map(|storage| (std::mem::take(&mut self.config), storage))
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
        for host in &admitted.ssh_hosts {
            if !self.config.ssh_hosts.contains(host) {
                super::verify_host_credentials(host).map_err(|_| ProtectedSaveFailure::InvalidSettings)?;
            }
        }
        let storage = self.storage.take().ok_or(ReopenRequired)?;
        self.suspend_runtime_credentials();
        let (storage, outcome) = storage.save_with_snapshot(&payload).map_err(|_| ReopenRequired)?;
        self.storage = Some(storage);
        // A throttled save did not retry a failed cleanup. Keep its warning
        // until a subsequent snapshot actually verifies retention.
        use ProtectedSnapshotOutcome::{NotDue, WrittenRotationIncomplete};
        if (self.snapshot, outcome) != (WrittenRotationIncomplete, NotDue) {
            self.snapshot = outcome;
        }
        self.config = admitted;
        self.resume_runtime_credentials();
        Ok(())
    }

    pub(super) fn export_saved_backup(
        &self,
        path: &std::path::Path,
        password: &str,
    ) -> Result<(), String> {
        let storage = self.storage.as_ref().ok_or("Reopen the protected vault before exporting.")?;
        let saved = active_payload::decode(&storage.backup_payload()?)?;
        super::verify_local_credentials(&saved.settings.config)?;
        let portable = super::PortableBackup::capture_with(saved.settings.config, crate::remote_desktop::credentials::load_exact)?;
        super::write_verified_backup(path, password, &admission::encode(&portable)?)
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
        super::verify_local_credentials(&admitted).map_err(RestoreWriteFailure::Refused)?;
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
        self.suspend_runtime_credentials();
        self.storage = Some(
            storage
                .restore_with_rollback(&payload, source, &rollback)
                .map_err(|_| RestoreWriteFailure::Unconfirmed {
                    rollback_name: rollback.file_name().to_string_lossy().into_owned(),
                })?,
        );
        self.config = admitted;
        self.resume_runtime_credentials();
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
        let admitted = admission::admit_bound_for_runtime(&encoded).map_err(|_| InvalidSettings)?;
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
            Ok(payload) => {
                Self::Active(Box::new(ProtectedStartup {
                    config: payload.settings.config,
                    authority: payload.authority,
                    storage: Some(storage),
                    snapshot: ProtectedSnapshotOutcome::NotDue,
                    runtime_credentials: false,
                }))
            },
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
