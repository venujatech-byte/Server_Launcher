//! Change only the authenticated slot under the existing desktop lease.
//! Reopening a detached Vault by path would bypass this generation's ownership.
use super::*;
use crate::vault::{
    derive,
    profile::{ColdProfile, ConfigRoot},
    recovery::{decode, RecoveryOwner},
    unwrap_slot, KeyChangeError, KeyChangeOutcome, RecoveryConfirmation, RecoveryProposal,
    PRIMARY as PASSWORD, RECOVERY,
};
use std::{os::unix::fs::MetadataExt, path::Path};

#[path = "profile_convenience.rs"]
mod convenience;

#[derive(Clone, Copy)]
enum Factor<'a> {
    Password(&'a str),
    Recovery(&'a str),
    ViewingPin(&'a str, &'a std::fs::File),
}

impl Factor<'_> {
    fn open(self, envelope: &Envelope) -> Result<(Key, Zeroizing<Vec<u8>>)> {
        let header = &envelope.header;
        let key = match self {
            Self::ViewingPin(pin, directory) => {
                return convenience::authenticate_convenience(envelope, Some(pin), directory, true);
            }
            Self::Password(text) => {
                unwrap_slot(&header.primary, &derive(&header.key_mode, text)?, PASSWORD)?
            }
            Self::Recovery(text) if header.password_mode() => unwrap_slot(
                header.recovery.as_ref().ok_or(INVALID)?,
                &decode(text)?,
                RECOVERY,
            )?,
            _ => return Err(INVALID.into()),
        };
        let data = authenticate_payload(header, &envelope.tag, &envelope.body, &key)?;
        Ok((key, data))
    }
}

impl ProtectedProfileSession {
    pub fn has_recovery_key(&self) -> bool {
        self.header.recovery.is_some()
    }

    fn owner(&self) -> RecoveryOwner {
        RecoveryOwner::Profile {
            device: self.generation.dev(),
            inode: self.generation.ino(),
        }
    }

    pub fn propose_recovery_key(&self, home: &Path) -> Result<RecoveryProposal> {
        let root = self.selected_root(home)?;
        self.verify_current()?;
        root.recheck().map_err(|_| REOPEN)?;
        if !self.header.password_mode() {
            return Err(INVALID.into());
        }
        RecoveryProposal::prepare(&self.key, self.owner(), self.proof.tag, self.proof.body)
    }

    pub fn confirm_recovery_key(
        self,
        home: &Path,
        pending: RecoveryConfirmation,
        reentered: &str,
        current: &str,
    ) -> KeyChangeOutcome<Self> {
        self.edit_factor(home, Factor::Recovery(reentered), |session, disk| {
            let slot = pending.authorize(
                session.owner(),
                session.proof.tag,
                session.proof.body,
                reentered,
                |slot, candidate| {
                    let key = unwrap_slot(slot, candidate, RECOVERY)?;
                    authenticate_payload(&disk.header, &disk.tag, &disk.body, &key)?;
                    Factor::Password(current).open(disk).map(drop)
                },
            )?;
            let mut header = disk.header.clone();
            header.recovery = Some(slot);
            Ok(header)
        })
    }

    pub fn change_password(
        self,
        home: &Path,
        current: &str,
        replacement: &str,
    ) -> KeyChangeOutcome<Self> {
        self.edit_factor(home, Factor::Password(replacement), |session, disk| {
            if current == replacement
                || replacement.chars().count() > 256
                || !disk.header.accepts_password(replacement)
            {
                return Err(INVALID.into());
            }
            Factor::Password(current).open(disk)?;
            disk.header.new_password(&session.key, replacement)
        })
    }

    fn edit_factor(
        self,
        home: &Path,
        verify: Factor<'_>,
        prepare: impl FnOnce(&Self, &Envelope) -> Result<Header>,
    ) -> KeyChangeOutcome<Self> {
        use KeyChangeOutcome::{Changed, Rejected, ReopenRequired};
        let Ok(root) = self.selected_root(home) else {
            return ReopenRequired;
        };
        let Ok(before) = self.current_envelope() else {
            return ReopenRequired;
        };
        let Ok(header) = prepare(&self, &before) else {
            return if self.verify_current().is_ok() && root.recheck().is_ok() {
                Rejected(self)
            } else {
                ReopenRequired
            };
        };
        self.commit_factor(&root, header, before.body, verify)
            .map_or(ReopenRequired, Changed)
    }

    fn commit_factor(
        self,
        root: &ConfigRoot,
        header: Header,
        body: Vec<u8>,
        verify: Factor<'_>,
    ) -> Result<Self> {
        let recheck = || root.recheck().map_err(|_| REOPEN.to_string());
        recheck()?;
        // No new DEK or body nonce. Authenticate the changed factor against
        // both fresh descriptors, not just the key retained by this session.
        let staged = self.stage_envelope(header, body, |e| verify.open(e).map(drop))?;
        let saved = self.publish(staged, |_| recheck())?;
        verify.open(&saved.current_envelope()?)?;
        saved.verify_current()?;
        recheck()?;
        Ok(saved)
    }
}

impl ConfigRoot {
    /// A recovery key never admits the desktop. Authenticate and validate
    /// before changing any bytes, then require a separate password sign-in.
    pub fn reset_password_with_recovery(
        &self,
        recovery: &str,
        replacement: &str,
        validate: impl FnOnce(&[u8]) -> Result<()>,
    ) -> std::result::Result<(), KeyChangeError> {
        use KeyChangeError::{Rejected, ReopenRequired};
        let Ok(ColdProfile::Protected(lease)) = self.cold_profile() else {
            return Err(ReopenRequired);
        };
        let (session, payload) = lease
            .authenticate(|file| {
                let disk = read_envelope(file)?;
                let (key, payload) = Factor::Recovery(recovery).open(&disk)?;
                Ok((disk, key, payload))
            })
            .map_err(|_| Rejected)?;
        if replacement.chars().count() > 256 || !session.header.accepts_password(replacement) {
            return Err(Rejected);
        }
        validate(&payload).map_err(|_| Rejected)?;
        drop(payload);
        let mut header = session
            .header
            .new_password(&session.key, replacement)
            .map_err(|_| Rejected)?;
        let old_convenience = [header.convenience.take(), header.reveal_pin.take()];
        let disk = session.current_envelope().map_err(|_| ReopenRequired)?;
        session
            .commit_factor(self, header, disk.body, Factor::Password(replacement))
            .map(drop)
            .map_err(|_| ReopenRequired)?;
        for slot in old_convenience.into_iter().flatten() {
            let _ = crate::credential_store::discard_vault(&slot.reference);
        }
        Ok(())
    }
}
