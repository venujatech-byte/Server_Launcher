//! Cold authenticated restore only. No file picker, live App, or alternate
//! startup route. The review owns both authenticated generations.

use super::{
    admission,
    cold_startup::{admitted_config, encode_candidate, ProtectedStartup, RestoreWriteFailure},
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

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RestorePreview {
    pub operation: RestoreOperation,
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
        Self::stage_recoverable(destination, selected, source_passphrase, operation)
            .map_err(|(_, error)| error)
    }

    pub(crate) fn stage_recoverable(
        destination: Box<ProtectedStartup>,
        selected: File,
        source_passphrase: &str,
        operation: RestoreOperation,
    ) -> Result<Self, (Box<ProtectedStartup>, String)> {
        Self::stage_source(destination, operation, |_| {
            ProtectedRestoreSource::authenticate(selected, source_passphrase)
        })
    }

    pub(crate) fn stage_automatic_recoverable(
        destination: Box<ProtectedStartup>,
        selected: &AutomaticSnapshot,
        operation: RestoreOperation,
    ) -> Result<Self, (Box<ProtectedStartup>, String)> {
        Self::stage_source(destination, operation, |destination| {
            destination.authenticate_automatic_snapshot(selected)
        })
    }

    fn stage_source(
        destination: Box<ProtectedStartup>,
        operation: RestoreOperation,
        open: impl FnOnce(&ProtectedStartup) -> Result<ProtectedRestoreSource, String>,
    ) -> Result<Self, (Box<ProtectedStartup>, String)> {
        let (source, preview, candidate) = match (|| {
            let source = open(&destination)?;
            let (preview, _, candidate) = plan(&destination, &source, operation)?;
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
        let (preview, candidate, bytes) =
            plan(&self.destination, &self.source, explicitly_confirmed)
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
) -> Result<(RestorePreview, ConfigFile, Zeroizing<Vec<u8>>), String> {
    let current = destination
        .config()
        .ok_or("Reopen the protected vault before restoring.")?;
    // Manual exports use ordinary serde order. Normalize object order only
    // after rejecting duplicates and data the typed decoder would lose.
    let data = source.recheck()?;
    let admission::StrictJson(raw) =
        serde_json::from_slice(data).map_err(|_| admission::INVALID)?;
    let backup = PortableBackup::from_bytes(data)?;
    let typed = serde_json::to_value(&backup).map_err(|_| admission::INVALID)?;
    if !admission::preserves_source(&raw, &typed) {
        return Err(admission::LOSSY.into());
    }
    let incoming = admitted_config(&admission::encode(&backup)?)?;
    let counts = BackupPreview::new(&incoming, true);
    let candidate = match operation {
        RestoreOperation::Replace => incoming,
        RestoreOperation::MergeServers => {
            let mut current = current.clone();
            let defaults =
                admission::admit_for_runtime(br#"{"servers":[],"ssh_hosts":[]}"#)?.config;
            add_new_servers(&mut current, incoming, &defaults)?;
            current
        }
    };
    let preview = RestorePreview {
        operation,
        current: BackupPreview::new(current, true),
        incoming: counts,
        result: BackupPreview::new(&candidate, true),
    };
    let (candidate, bytes) =
        encode_candidate(&candidate).map_err(|_| "The reviewed settings are invalid.")?;
    Ok((preview, candidate, bytes))
}
