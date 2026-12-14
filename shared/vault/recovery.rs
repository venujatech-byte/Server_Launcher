//! Passphrase vault operations only. The caller owns the trusted profile lease
//! and must never pass an imported backup as the active profile.
use super::*;

#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq, Eq)]
pub enum KeyChangeError {
    /// Authentication, validation or preparation failed before the writer ran.
    Rejected,
    /// The writer or subsequent proof failed. Discard the session: a replacement
    /// may already be durable. Never retry automatically or overwrite with a backup.
    ReopenRequired,
}

impl Vault {
    fn password_mode(&self) -> bool {
        matches!(self.header.key_mode, Mode::Password { argon2id: KDF, .. })
    }

    /// Cold reset. Authenticate the independent recovery slot and require the
    /// application's complete schema check before touching the password slot.
    /// Return no live session: normal sign-in is a separate operation.
    pub fn reset_password_with_recovery(
        self,
        recovery: &str,
        replacement: &str,
        validate: impl FnOnce(&[u8]) -> Result<()>,
    ) -> std::result::Result<(), KeyChangeError> {
        use KeyChangeError::Rejected;
        if !self.password_mode()
            || recovery.len() != 43
            || replacement.trim() == recovery
            || replacement.trim().chars().count() < 12
            || replacement.chars().any(char::is_control)
        {
            return Err(Rejected);
        }
        let mut unlocked = self.recover(recovery).map_err(|_| Rejected)?;
        validate(&unlocked.read().map_err(|_| Rejected)?).map_err(|_| Rejected)?;
        let mut header = unlocked.vault.header.clone();
        (header.key_mode, header.primary) =
            primary(&unlocked.key, replacement).map_err(|_| Rejected)?;
        unlocked.commit_slot(header, |disk| disk.unlock(replacement))
    }
}

impl UnlockedVault {
    fn commit_slot(
        &mut self,
        header: Header,
        reopen: impl FnOnce(Vault) -> Result<Self>,
    ) -> std::result::Result<(), KeyChangeError> {
        use KeyChangeError::ReopenRequired;
        let _guard = self
            .commit_guarded(header, self.vault.body.clone(), None)
            .map_err(|_| ReopenRequired)?;
        // The normal unlock authenticates both tags. Checking the exact header
        // tag and ciphertext also excludes another generation using the same key.
        let fresh = Vault::open(&self.vault.path)
            .and_then(reopen)
            .map_err(|_| ReopenRequired)?;
        if fresh.vault.tag != self.vault.tag || fresh.vault.body != self.vault.body {
            return Err(ReopenRequired);
        }
        Ok(())
    }
}
