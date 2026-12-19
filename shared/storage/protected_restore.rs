//! Cold authenticated restore only. No file picker, live App, or alternate
//! startup route. The review owns both authenticated generations.

use super::{
    admission,
    cold_startup::{ProtectedStartup, RestoreWriteFailure},
    restore_plan::add_new_servers,
    BackupPreview, PortableBackup,
};
use crate::config::ConfigFile;
use launcher_core::vault::profile::{AutomaticSnapshot, ProtectedRestoreSource, ProtectedRollback};
use std::fs::File;
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RestoreOperation {
    MergeServers,
    Replace,
}

// Chosen before authentication. A failed unlock or invalid payload
// never retries with a different decoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RestoreFormat {
    Portable,
    MigrationArchive,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RestorePreview {
    pub operation: RestoreOperation,
    pub format: RestoreFormat,
    pub current: BackupPreview,
    pub incoming: BackupPreview,
    pub result: BackupPreview,
}

pub(crate) struct ProtectedRestoreReview {
    destination: Box<ProtectedStartup>,
    source: ProtectedRestoreSource,
    preview: RestorePreview,
    candidate: Zeroizing<Vec<u8>>,
}

impl ProtectedRestoreReview {
    pub(crate) fn stage(
        destination: Box<ProtectedStartup>,
        selected: File,
        source_passphrase: &str,
        operation: RestoreOperation,
    ) -> Result<Self, String> {
        Self::stage_recoverable(
            destination,
            selected,
            source_passphrase,
            operation,
            RestoreFormat::Portable,
        )
        .map_err(|(_, error)| error)
    }

    pub(crate) fn stage_recoverable(
        destination: Box<ProtectedStartup>,
        selected: File,
        source_passphrase: &str,
        operation: RestoreOperation,
        format: RestoreFormat,
    ) -> Result<Self, (Box<ProtectedStartup>, String)> {
        Self::stage_source(destination, operation, format, |_| {
            ProtectedRestoreSource::authenticate(selected, source_passphrase)
        })
    }

    pub(crate) fn stage_automatic_recoverable(
        destination: Box<ProtectedStartup>,
        selected: &AutomaticSnapshot,
        operation: RestoreOperation,
    ) -> Result<Self, (Box<ProtectedStartup>, String)> {
        Self::stage_source(
            destination,
            operation,
            RestoreFormat::Portable,
            |destination| destination.authenticate_automatic_snapshot(selected),
        )
    }

    fn stage_source(
        destination: Box<ProtectedStartup>,
        operation: RestoreOperation,
        format: RestoreFormat,
        open: impl FnOnce(&ProtectedStartup) -> Result<ProtectedRestoreSource, String>,
    ) -> Result<Self, (Box<ProtectedStartup>, String)> {
        let (source, preview, candidate) = match (|| {
            let source = open(&destination)?;
            let (preview, _, candidate) = plan(&destination, &source, operation, format)?;
            Ok::<_, String>((source, preview, candidate))
        })() {
            Ok(review) => review,
            Err(error) => return Err((destination, error)),
        };
        Ok(Self {
            destination,
            source,
            preview,
            candidate,
        })
    }

    pub(crate) fn cancel(self) -> Box<ProtectedStartup> {
        self.destination
    }

    pub(crate) fn preview(&self) -> &RestorePreview {
        &self.preview
    }

    pub(crate) fn confirm(
        mut self,
        explicitly_confirmed: RestoreOperation,
        rollback_id: [u8; 16],
    ) -> Result<(Box<ProtectedStartup>, ProtectedRollback), RestoreWriteFailure> {
        if self.preview.operation != explicitly_confirmed {
            return Err(RestoreWriteFailure::Refused(
                "Restore no longer matches its review.".into(),
            ));
        }
        let (preview, candidate, bytes) = plan(
            &self.destination,
            &self.source,
            explicitly_confirmed,
            self.preview.format,
        )
        .map_err(RestoreWriteFailure::Refused)?;
        if preview != self.preview || bytes != self.candidate {
            return Err(RestoreWriteFailure::Refused(
                "Restore no longer matches its review.".into(),
            ));
        }
        let rollback = self.destination.apply_reviewed_restore(
            &candidate,
            &self.candidate,
            &self.source,
            rollback_id,
        )?;
        Ok((self.destination, rollback))
    }
}

fn plan(
    destination: &ProtectedStartup,
    source: &ProtectedRestoreSource,
    operation: RestoreOperation,
    format: RestoreFormat,
) -> Result<(RestorePreview, ConfigFile, Zeroizing<Vec<u8>>), String> {
    let current = destination
        .config()
        .ok_or("Reopen the protected vault before restoring.")?;
    let data = source.recheck()?;
    let incoming = match format {
        // The independent migration archive contains the original settings,
        // not a portable backup wrapper. Require the same admission as activation.
        RestoreFormat::MigrationArchive => {
            let mut settings = admission::admit_migration_source(data)?;
            settings.credentials = PortableBackup::capture_with(settings.config.clone(), crate::remote_desktop::credentials::load_exact)?.credentials;
            settings
        },
        // A same-vault authenticated managed snapshot can carry a private
        // payload. Extract settings only; the destination keeps its authority.
        RestoreFormat::Portable if source.is_managed_snapshot() => {
            let mut settings = super::active_payload::decode(data)?.settings;
            if settings.credentials.values().all(|s| s.ssh.is_empty() && s.rdp.is_empty() && s.vnc.is_empty()) && settings.config.ssh_hosts.iter().any(|h| crate::remote_desktop::credentials::references(h).next().is_some()) {
                settings.credentials = PortableBackup::capture_with(settings.config.clone(), crate::remote_desktop::credentials::load_exact)?.credentials;
            }
            settings
        },
        RestoreFormat::Portable => {
            // Manual exports use ordinary serde order. Normalize object order
            // after rejecting duplicates and data the typed decoder would lose.
            let admission::StrictJson(raw) =
                serde_json::from_slice(data).map_err(|_| admission::INVALID)?;
            let backup = PortableBackup::from_bytes(data)?;
            let typed = serde_json::to_value(&backup).map_err(|_| admission::INVALID)?;
            if !admission::preserves_source(&raw, &typed) {
                return Err(admission::LOSSY.into());
            }
            backup
        }
    };
    // Match the first-protection boundary. An unfamiliar version cannot
    // safely be treated as ordinary extension data during a restore.
    if incoming.config.declares_unknown_format() {
        return Err("This version cannot restore the selected settings format.".into());
    }
    let counts = BackupPreview::new(&incoming.config, true);
    let (candidate, bytes) = match operation {
        RestoreOperation::Replace => destination.encode_restored_settings(incoming)?,
        RestoreOperation::MergeServers => {
            let mut current = current.clone();
            add_new_servers(&mut current, incoming.config)?;
            destination.encode_candidate(&current).map_err(|_| "The reviewed settings are invalid.")?
        }
    };
    let preview = RestorePreview {
        operation, format,
        current: BackupPreview::new(current, true),
        incoming: counts,
        result: BackupPreview::new(&candidate, true),
    };
    Ok((preview, candidate, bytes))
}
