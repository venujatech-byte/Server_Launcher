use super::{admission, PortableBackup};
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
    storage: Option<ProtectedProfileSession>,
    snapshot: ProtectedSnapshotOutcome,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ProtectedSaveFailure {
    InvalidSettings,
    ReopenRequired,
}

impl ProtectedStartup {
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
        let (Some(storage), Ok((_, payload))) = (&self.storage, encode_candidate(snapshot)) else {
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

    pub(crate) fn last_snapshot_outcome(&self) -> ProtectedSnapshotOutcome {
        self.snapshot
    }

    pub(crate) fn save(&mut self, candidate: &ConfigFile) -> Result<(), ProtectedSaveFailure> {
        use ProtectedSaveFailure::ReopenRequired;
        if self.storage.is_none() {
            return Err(ReopenRequired);
        }
        let (admitted, payload) = encode_candidate(candidate)?;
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
        super::write_verified_backup(path, password, &storage.backup_payload()?)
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
        let (admitted, payload) = encode_candidate(candidate).map_err(|_| {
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
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RestoreWriteFailure {
    Refused(String),
    /// The rollback was durably verified; the active result must be reopened.
    Unconfirmed {
        rollback_name: String,
    },
}

pub(super) fn encode_candidate(
    candidate: &ConfigFile,
) -> Result<(ConfigFile, Zeroizing<Vec<u8>>), ProtectedSaveFailure> {
    use ProtectedSaveFailure::InvalidSettings;
    // Inline SSH passwords deliberately do not serialize. Refuse them
    // before serialization rather than accepting a silently lossy save.
    if candidate
        .ssh_hosts
        .iter()
        .any(|host| !host.password.is_empty())
    {
        return Err(InvalidSettings);
    }
    let encoded = Zeroizing::new(serde_json::to_vec(candidate).map_err(|_| InvalidSettings)?);
    let admitted = admission::admit_for_runtime(&encoded).map_err(|_| InvalidSettings)?;
    let payload = admission::encode(&admitted).map_err(|_| InvalidSettings)?;
    Ok((admitted.config, payload))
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
        match admitted_config(&data) {
            Ok(config) => Self::Active(Box::new(ProtectedStartup {
                config,
                storage: Some(storage),
                snapshot: ProtectedSnapshotOutcome::NotDue,
            })),
            Err(_) => Self::Blocked(ColdStartupBlock::InvalidSettings),
        }
    }
}

pub(super) fn admitted_config(authenticated: &[u8]) -> Result<ConfigFile, String> {
    let portable = PortableBackup::from_bytes(authenticated)?;
    if portable
        .credentials
        .values()
        .any(|entry| !entry.ssh.is_empty() || !entry.rdp.is_empty() || !entry.vnc.is_empty())
    {
        return Err(admission::SECRETS.into());
    }
    let encoded =
        Zeroizing::new(serde_json::to_vec(&portable.config).map_err(|_| admission::INVALID)?);
    drop(portable);
    let admitted = admission::admit_for_runtime(&encoded)?;
    // Exact canonical comparison rejects ignored fields, duplicate keys,
    // unsupported credential material, and defaults the live app would
    // silently normalize. This is the schema produced by cold activation.
    if admission::encode(&admitted)?.as_slice() != authenticated {
        return Err(admission::LOSSY.into());
    }
    Ok(admitted.config)
}

#[path = "protected_factors.rs"]
mod protected_factors;
