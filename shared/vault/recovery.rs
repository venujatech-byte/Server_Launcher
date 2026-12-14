//! Passphrase vault operations only. The caller owns the trusted profile lease
//! and must never pass an imported backup as the active profile.
//! Rewraps keep the same data key: they do not revoke a compromised key or
//! access through earlier encrypted archives and vault copies.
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

/// A live key change takes ownership of the unlocked session.
#[must_use]
pub enum KeyChangeOutcome {
    Changed(UnlockedVault),
    /// Input or preparation was rejected before the writer ran.
    Rejected(UnlockedVault),
    /// No unlocked handle survives. Clear any typed settings and credentials
    /// cached by the caller. Open the vault afresh and authenticate normally;
    /// never fall back to plaintext or retry the key change automatically.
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

/// An ephemeral display. Nothing has been written; hiding consumes the only
/// plaintext owned by the proposal. The TTL controls display and confirmation,
/// not memory lifetime. The UI must drop this value, wipe any copies and clear
/// rendered/input state on cancel, focus loss or expiry.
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

    fn accepts_password(&self, password: &str) -> bool {
        if !self.password_mode()
            || password.trim().chars().count() < 12
            || password.chars().any(char::is_control)
        {
            return false;
        }
        // Keep the two factors independent without storing a recovery-key hash.
        match (&self.header.recovery, decode(password.trim())) {
            (Some(slot), Ok(key)) => unseal(&key, slot.nonce, RECOVERY, &slot.wrapped).is_err(),
            _ => true,
        }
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
        if recovery.len() != 43 || !self.accepts_password(replacement) {
            return Err(Rejected);
        }
        let unlocked = self.recover(recovery).map_err(|_| Rejected)?;
        validate(&unlocked.read().map_err(|_| Rejected)?).map_err(|_| Rejected)?;
        let header = unlocked
            .password_header(replacement)
            .map_err(|_| Rejected)?;
        unlocked
            .commit_slot(header, |disk| disk.unlock(replacement))
            .map(drop)
            .ok_or(KeyChangeError::ReopenRequired)
    }
}

impl UnlockedVault {
    /// For an already validated password profile; takes the unlocked session.
    pub fn change_password(self, current: &str, replacement: &str) -> KeyChangeOutcome {
        if current == replacement
            || !self.vault.accepts_password(replacement)
            || self.reauthenticate(current).is_err()
        {
            return KeyChangeOutcome::Rejected(self);
        }
        let Ok(header) = self.password_header(replacement) else {
            return KeyChangeOutcome::Rejected(self);
        };
        self.commit_slot(header, |disk| disk.unlock(replacement))
            .map_or(KeyChangeOutcome::ReopenRequired, KeyChangeOutcome::Changed)
    }

    fn password_header(&self, replacement: &str) -> Result<Header> {
        let mut header = self.vault.header.clone();
        (header.key_mode, header.primary) = primary(&self.key, replacement)?;
        Ok(header)
    }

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
        self,
        pending: RecoveryConfirmation,
        reentered: &str,
        current: &str,
    ) -> KeyChangeOutcome {
        let Ok(header) = self.recovery_header(pending, reentered, current) else {
            return KeyChangeOutcome::Rejected(self);
        };
        self.commit_slot(header, |disk| disk.recover(reentered))
            .map_or(KeyChangeOutcome::ReopenRequired, KeyChangeOutcome::Changed)
    }

    fn recovery_header(
        &self,
        pending: RecoveryConfirmation,
        reentered: &str,
        current: &str,
    ) -> Result<Header> {
        if pending.expired()
            || pending.path != self.vault.path
            || pending.tag != self.vault.tag
            || pending.body_hash != <[u8; 32]>::from(Sha256::digest(&self.vault.body))
        {
            return Err(INVALID.into());
        }
        // Verify all 32 bytes by authenticating the actual proposed wrap.
        let candidate = decode(reentered)?;
        self.vault
            .verify_slot(&pending.slot, &candidate, RECOVERY)?;
        self.reauthenticate(current)?;
        if pending.expired() {
            return Err(INVALID.into());
        }
        let mut header = self.vault.header.clone();
        header.recovery = Some(pending.slot);
        Ok(header)
    }

    fn commit_slot(
        mut self,
        header: Header,
        reopen: impl FnOnce(Vault) -> Result<Self>,
    ) -> Option<Self> {
        let _guard = self
            .commit_guarded(header, self.vault.body.clone(), None)
            .ok()?;
        // The changed slot authenticates both tags. Check the exact header
        // tag and ciphertext to exclude another generation using the same key.
        let fresh = Vault::open(&self.vault.path).and_then(reopen).ok()?;
        if fresh.vault.tag != self.vault.tag || fresh.vault.body != self.vault.body {
            return None;
        }
        Some(self)
    }
}
