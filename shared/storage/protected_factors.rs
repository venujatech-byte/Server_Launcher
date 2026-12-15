//! Transfer, never copy, the active lease to a key ceremony worker.
use super::{admitted_config, ColdStartup, ConfigRoot, ProtectedProfileSession, ProtectedStartup};
use launcher_core::vault::{
    KeyChangeError, KeyChangeOutcome, RecoveryConfirmation, RecoveryProposal,
};
use std::path::Path;

impl ProtectedStartup {
    /// Leave an explicitly retired placeholder. Normal frame dispatch and
    /// edits must stay suspended until the worker returns the owned session.
    pub(crate) fn take_for_key_change(&mut self) -> Option<Box<Self>> {
        Some(Box::new(Self {
            storage: Some(self.storage.take()?),
            config: std::mem::take(&mut self.config),
            authority: std::mem::take(&mut self.authority),
            snapshot: self.snapshot,
        }))
    }

    pub(crate) fn has_recovery_key(&self) -> bool {
        self.storage
            .as_ref()
            .is_some_and(ProtectedProfileSession::has_recovery_key)
    }

    pub(crate) fn propose_recovery_key(&self, home: &Path) -> Result<RecoveryProposal, String> {
        self.storage
            .as_ref()
            .ok_or("Reopen protected settings.")?
            .propose_recovery_key(home)
    }

    pub(crate) fn confirm_recovery_key(
        &mut self,
        home: &Path,
        pending: RecoveryConfirmation,
        reentered: &str,
        current: &str,
    ) -> Result<(), KeyChangeError> {
        self.edit_key(|session| session.confirm_recovery_key(home, pending, reentered, current))
    }

    pub(crate) fn change_password(
        &mut self,
        home: &Path,
        current: &str,
        replacement: &str,
    ) -> Result<(), KeyChangeError> {
        self.edit_key(|session| session.change_password(home, current, replacement))
    }

    fn edit_key(
        &mut self,
        edit: impl FnOnce(ProtectedProfileSession) -> KeyChangeOutcome<ProtectedProfileSession>,
    ) -> Result<(), KeyChangeError> {
        use KeyChangeError::{Rejected, ReopenRequired};
        match edit(self.storage.take().ok_or(ReopenRequired)?) {
            KeyChangeOutcome::Changed(saved) => {
                self.storage = Some(saved);
                Ok(())
            }
            KeyChangeOutcome::Rejected(unchanged) => {
                self.storage = Some(unchanged);
                Err(Rejected)
            }
            KeyChangeOutcome::ReopenRequired => {
                self.config = Default::default();
                self.authority = Default::default();
                Err(ReopenRequired)
            }
        }
    }
}

impl ColdStartup {
    pub(crate) fn reset_password_with_recovery(
        root: &ConfigRoot,
        recovery: &str,
        replacement: &str,
    ) -> Result<(), KeyChangeError> {
        root.reset_password_with_recovery(recovery, replacement, |payload| {
            admitted_config(payload).map(drop)
        })
    }
}
