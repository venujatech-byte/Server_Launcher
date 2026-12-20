//! Transfer, never copy, the active lease to a key ceremony worker.
use super::{admitted_config, ColdStartup, ConfigRoot, ProtectedProfileSession, ProtectedStartup};
use launcher_core::vault::{
    ConvenienceMode, KeyChangeError, KeyChangeOutcome, RecoveryConfirmation, RecoveryProposal,
};
use std::path::Path;

impl ProtectedStartup {
    /// Leave an explicitly retired placeholder. Normal frame dispatch and
    /// edits must stay suspended until the worker returns the owned session.
    pub(crate) fn take_for_key_change(&mut self) -> Option<Box<Self>> {
        let storage = self.storage.take()?;
        self.suspend_runtime_credentials();
        Some(Box::new(Self {
            storage: Some(storage),
            config: std::mem::take(&mut self.config),
            credentials: std::mem::take(&mut self.credentials),
            authority: std::mem::take(&mut self.authority),
            snapshot: self.snapshot,
            runtime_credentials: std::mem::take(&mut self.runtime_credentials),
        }))
    }

    pub(crate) fn has_recovery_key(&self) -> bool {
        self.storage
            .as_ref()
            .is_some_and(ProtectedProfileSession::has_recovery_key)
    }

    pub(crate) fn convenience_mode(&self) -> ConvenienceMode {
        self.storage.as_ref().map_or(
            ConvenienceMode::Password,
            ProtectedProfileSession::convenience_mode,
        )
    }

    pub(crate) fn has_pin(&self) -> bool {
        self.storage.as_ref().is_some_and(ProtectedProfileSession::has_pin)
    }

    pub(crate) fn verify_pin(&self, pin: &str) -> Result<(), String> {
        self.storage
            .as_ref()
            .ok_or("Reopen protected settings.")?
            .verify_pin(pin)
    }

    pub(crate) fn disable_sign_in_with_pin(&mut self, home: &Path, pin: &str) -> Result<(), KeyChangeError> {
        self.edit_key(|session| session.disable_sign_in_with_pin(home, pin))
    }

    pub(crate) fn set_convenience(
        &mut self,
        home: &Path,
        current: &str,
        mode: ConvenienceMode,
        pin: Option<&str>,
    ) -> Result<(), KeyChangeError> {
        self.edit_key(|session| session.set_convenience(home, current, mode, pin))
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
        let storage = self.storage.take().ok_or(ReopenRequired)?;
        self.suspend_runtime_credentials();
        match edit(storage) {
            KeyChangeOutcome::Changed(saved) => {
                self.storage = Some(saved);
                self.resume_runtime_credentials();
                Ok(())
            }
            KeyChangeOutcome::Rejected(unchanged) => {
                self.storage = Some(unchanged);
                self.resume_runtime_credentials();
                Err(Rejected)
            }
            KeyChangeOutcome::ReopenRequired => {
                self.config = Default::default();
                self.credentials.clear();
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
