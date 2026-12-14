//! Passphrase vault operations only. The caller owns the trusted profile lease
//! and must never pass an imported backup as the active profile.
use super::*;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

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

const LIFETIME: Duration = Duration::from_secs(5 * 60);

pub(super) fn decode(text: &str) -> Result<Key> {
    let mut key = Zeroizing::new([0; 32]);
    if text.len() != 43 || URL_SAFE_NO_PAD.decode_slice(text, &mut key[..]) != Ok(32) {
        return Err(INVALID.into());
    }
    Ok(key)
}

/// An ephemeral display. Drop on cancel, focus loss or expiry. Nothing has
/// been written; hiding consumes the only plaintext owned by the proposal.
pub struct RecoveryProposal {
    display: Zeroizing<String>,
    pending: RecoveryConfirmation,
}

/// No plaintext factor or data key. The prepared wrap only works for this
/// exact file generation. Neither stage is clonable or loggable.
pub struct RecoveryConfirmation {
    created: Instant,
    path: PathBuf,
    tag: [u8; 16],
    body_hash: [u8; 32],
    slot: Slot,
}

impl RecoveryProposal {
    pub fn visible_key(&self) -> Option<&str> {
        (!self.pending.expired()).then_some(self.display.as_str())
    }

    pub fn hide(self) -> RecoveryConfirmation {
        self.pending
    }
}

impl RecoveryConfirmation {
    pub fn expired(&self) -> bool {
        self.created.elapsed() >= LIFETIME
    }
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
    fn reauthenticate(&self, current: &str) -> Result<()> {
        let header = &self.vault.header;
        let kek = derive(&header.key_mode, current)?;
        self.vault
            .verify_slot(&header.primary, &kek, PRIMARY)
            .map(drop)
    }

    pub fn propose_recovery_key(&self) -> Result<RecoveryProposal> {
        if !self.vault.password_mode() {
            return Err(INVALID.into());
        }
        let secret = Zeroizing::new(random()?);
        Ok(RecoveryProposal {
            display: Zeroizing::new(URL_SAFE_NO_PAD.encode(&secret[..])),
            pending: RecoveryConfirmation {
                created: Instant::now(),
                path: self.vault.path.clone(),
                tag: self.vault.tag,
                body_hash: Sha256::digest(&self.vault.body).into(),
                slot: wrap(&self.key, &secret, RECOVERY)?,
            },
        })
    }

    /// Consumes the hidden proposal even on failure. Existing encrypted
    /// archives keep their original recovery slots; this changes only this file.
    pub fn confirm_recovery_key(
        &mut self,
        pending: RecoveryConfirmation,
        reentered: &str,
        current: &str,
    ) -> std::result::Result<(), KeyChangeError> {
        use KeyChangeError::Rejected;
        if pending.expired()
            || pending.path != self.vault.path
            || pending.tag != self.vault.tag
            || pending.body_hash != <[u8; 32]>::from(Sha256::digest(&self.vault.body))
        {
            return Err(Rejected);
        }
        // Verify all 32 bytes by authenticating the actual proposed wrap.
        let candidate = decode(reentered).map_err(|_| Rejected)?;
        self.vault
            .verify_slot(&pending.slot, &candidate, RECOVERY)
            .map_err(|_| Rejected)?;
        self.reauthenticate(current).map_err(|_| Rejected)?;
        if pending.expired() {
            return Err(Rejected);
        }
        let mut header = self.vault.header.clone();
        header.recovery = Some(pending.slot);
        self.commit_slot(header, |disk| disk.recover(reentered))
    }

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
