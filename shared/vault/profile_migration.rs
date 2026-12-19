//! A reviewed first transition. The plaintext source is read-only, including
//! on success. Removing it, revoking old OS references or accepting a profile
//! without an explicit user decision is not part of this transaction.
use super::*;
use crate::vault::profile::lease::{migration_entry_absent, owned_directory, vault_entry_absent};
use crate::vault::profile::{ConfigRoot, ProfileTransitionIntent, ProfileTransitionLease};
use sha2::{Digest, Sha256};
use std::os::unix::fs::{MetadataExt, PermissionsExt};

const PENDING: &CStr = c".launcher-vault.preparing";
const ORIGINAL: &CStr = c"before-protection.slarchive";
const CHANGED: &str = "The settings changed. Close other launchers and review again.";
const PROFILE_BUSY: &str = "Another Server Launcher window or background process is using this profile. Exit the other instances from their tray menus, then retry.";
const UNCERTAIN: &str =
    "Protection could not be confirmed. The original was retained. Reopen before continuing.";
const STAGE_PRESENT: &str =
    "A previous protection attempt left a staging entry. It was not changed.";
const STAGE_UNKNOWN: &str = "Could not verify protected staging storage. Nothing was changed.";

fn require_free_staging_entry(profile: &File) -> Result<()> {
    // Check the reserved name without following or reading the old entry.
    // A link (even dangling) and any uninspectable entry are not absence.
    match open_at(profile, PENDING, libc::O_PATH) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Ok(_) => Err(STAGE_PRESENT.into()),
        Err(_) => Err(STAGE_UNKNOWN.into()),
    }
}

/// No live launcher or legacy writer may retain an unverified candidate
/// after the user changes or cancels the review. Drop releases both leases.
pub struct ReviewedMigration {
    owner: ConfigRoot,
    home: File,
    profile: ProfileTransitionLease,
    generation: Metadata,
    source_digest: [u8; 32],
    candidate: Zeroizing<Vec<u8>>,
    source_stamp: [u8; 32],
}

fn stamp(home: &File, pinned: &super::PinnedLegacySource<'_>) -> io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    hash.update(b"Server Launcher setup source v1");
    for m in [
        home.metadata()?,
        pinned.lease.profile.metadata()?,
        pinned.generation.clone(),
    ] {
        hash.update(m.dev().to_le_bytes());
        hash.update(m.ino().to_le_bytes());
    }
    let m = &pinned.generation;
    hash.update(m.len().to_le_bytes());
    hash.update(m.mtime().to_le_bytes());
    hash.update(m.mtime_nsec().to_le_bytes());
    hash.update(m.ctime().to_le_bytes());
    hash.update(m.ctime_nsec().to_le_bytes());
    hash.update(pinned.bytes());
    Ok(hash.finalize().into())
}

impl ConfigRoot {
    /// Tighten an existing inactive profile after the user approves the change.
    /// Keep the shared legacy lease so neither vault activation nor a cold
    /// restore can overlap this operation.
    pub fn make_legacy_directory_private(&self) -> io::Result<()> {
        let home = self.current()?;
        let open_profile = || open_at(&home, c"server-launcher", libc::O_RDONLY | libc::O_DIRECTORY);
        let profile = open_profile()?;
        profile.try_lock_shared().map_err(io::Error::from)?;
        let metadata = owned_directory(&profile)?;
        same_inode(&metadata, &owned_directory(&open_profile()?)?)?;
        if !migration_entry_absent(&profile)? || !vault_entry_absent(&profile)? {
            return Err(unsafe_layout());
        }
        private_file(&open_at(&profile, c"servers.json", libc::O_PATH)?)?;
        self.recheck()?;
        profile.set_permissions(std::fs::Permissions::from_mode(0o700))?;
        profile.sync_all()?;
        same_inode(&private_directory(&profile)?, &private_directory(&open_profile()?)?)?;
        self.recheck()
    }

    /// Check the exact canonical source before closing the legacy application.
    /// A stamp binds the inspected generation but confers no migration rights.
    /// The cold caller must re-run the inspection under an exclusive review.
    pub fn inspect_migration(&self, inspect: impl FnOnce(&[u8]) -> Result<()>) -> Result<[u8; 32]> {
        let home = open_at(
            &self.current().map_err(|_| CHANGED)?,
            c".",
            libc::O_RDONLY | libc::O_DIRECTORY,
        )
        .map_err(|_| CHANGED)?;
        home.try_lock_shared().map_err(|_| CHANGED)?;
        self.recheck().map_err(|_| CHANGED)?;
        let profile = ProfileTransitionLease::try_acquire(&home, ProfileTransitionIntent::SharedLegacy)
            .map_err(|_| "Protection requires an existing private profile (0700) and canonical settings file (0600).")?;
        require_free_staging_entry(&profile.profile)?;
        let pinned = profile.pin_legacy_for_review(&home).map_err(|_| CHANGED)?;
        inspect(pinned.bytes())?;
        pinned
            .recheck(&home)
            .and_then(|_| self.recheck())
            .map_err(|_| CHANGED)?;
        require_free_staging_entry(&profile.profile)?;
        stamp(&home, &pinned).map_err(|_| CHANGED.to_owned())
    }

    /// Capture the exact private canonical source. The caller must produce
    /// an approved lossless typed payload and a non-secret UI preview.
    /// Rejection (including an unsupported credential) makes no disk change.
    pub fn review_migration<T>(
        self,
        prepare: impl FnOnce(&[u8]) -> Result<(Zeroizing<Vec<u8>>, T)>,
    ) -> Result<(ReviewedMigration, T)> {
        let home = self.reserve_activation_root().map_err(|error| {
            if error.kind() == io::ErrorKind::WouldBlock { PROFILE_BUSY } else { CHANGED }
        })?;
        let profile = ProfileTransitionLease::try_acquire(
            &home,
            ProfileTransitionIntent::ReserveActivation,
        )
        .map_err(|error| {
            if error.kind() == io::ErrorKind::WouldBlock {
                PROFILE_BUSY
            } else {
                "Protection requires a private profile directory (0700) and canonical settings file (0600)."
            }
        })?;
        require_free_staging_entry(&profile.profile)?;
        let pinned = profile.pin_legacy_source(&home).map_err(|_| CHANGED)?;
        let (candidate, preview) = prepare(pinned.bytes())?;
        let generation = pinned.generation.clone();
        let source_digest = Sha256::digest(pinned.bytes()).into();
        pinned
            .recheck(&home)
            .and_then(|_| self.recheck())
            .map_err(|_| CHANGED)?;
        require_free_staging_entry(&profile.profile)?;
        let source_stamp = stamp(&home, &pinned).map_err(|_| CHANGED)?;
        drop(pinned);
        Ok((
            ReviewedMigration {
                owner: self,
                home,
                profile,
                generation,
                source_digest,
                candidate,
                source_stamp,
            },
            preview,
        ))
    }
}

impl ReviewedMigration {
    /// Read-only generation identity for a caller binding other reviewed data.
    pub fn source_stamp(&self) -> [u8; 32] {
        self.source_stamp
    }

    /// Match this exclusive review with the generation checked before closing.
    pub fn matches_source(&self, expected: &[u8; 32]) -> bool {
        self.source_stamp == *expected
    }

    /// Call only after explicit review and password confirmation. The backup
    /// has an independent data key and preserves the exact source bytes.
    /// The protected name appears only after both files authenticate. A
    /// failure after rename is ambiguous, never authority for a legacy retry.
    pub fn confirm(self, password: &str) -> Result<()> {
        if password.trim().chars().count() < 12
            || password.chars().count() > 256
            || password.chars().any(char::is_control)
        {
            return Err("Use a password of 12 to 256 characters.".into());
        }
        let Self {
            owner,
            home,
            profile,
            generation,
            source_digest,
            candidate,
            source_stamp: _,
        } = self;
        owner.recheck().map_err(|_| CHANGED)?;
        profile.recheck(&home).map_err(|_| CHANGED)?;
        require_free_staging_entry(&profile.profile)?;
        let pinned = profile.pin_legacy_source(&home).map_err(|_| CHANGED)?;
        check_generation(&generation, &pinned.file).map_err(|_| CHANGED)?;
        if <[u8; 32]>::from(Sha256::digest(pinned.bytes())) != source_digest {
            return Err(CHANGED.into());
        }
        let expected = Sha256::digest(&candidate);
        let stage = pinned.stage_at(&home, PENDING, password, |_| Ok(candidate))?;
        let archived = stage.archive_original(password)?;
        // After slow KDF work, recheck the exact reviewed root, archive,
        // profile and source again immediately before publishing the name.
        stage.publish_checked(&home, password, |staged| {
            let original = open_at(&staged.directory, ORIGINAL, libc::O_PATH)?;
            check_generation(&archived, &original)?;
            owner.recheck()
        })?;
        drop(pinned);

        let active = profile.promote(&home).map_err(|_| UNCERTAIN)?;
        let current = open_at(
            &home,
            c"server-launcher",
            libc::O_RDONLY | libc::O_DIRECTORY,
        )
        .map_err(|_| UNCERTAIN)?;
        let payload = active
            .read_with_password(&current, password)
            .map_err(|_| UNCERTAIN)?;
        if Sha256::digest(&payload) != expected {
            return Err(UNCERTAIN.into());
        }
        let directory = open_at(&current, DIRECTORY, libc::O_PATH | libc::O_DIRECTORY)
            .map_err(|_| UNCERTAIN)?;
        let original = open_at(&directory, ORIGINAL, libc::O_PATH).map_err(|_| UNCERTAIN)?;
        check_generation(&archived, &original)
            .and_then(|_| owner.recheck())
            .map_err(|_| UNCERTAIN.into())
    }
}

impl StagedActivation<'_, '_> {
    fn archive_original(&self, password: &str) -> Result<Metadata> {
        let (header, body, key) = new_password_contents(password, self.source.bytes())?;
        let mut output = create_private_at(&self.directory, ORIGINAL).map_err(storage_error)?;
        write_envelope(&mut output, &header, &body, &key)?;
        output
            .sync_all()
            .and_then(|_| self.directory.sync_all())
            .map_err(storage_error)?;
        let stamp = private_file(&output).map_err(storage_error)?;
        let fresh = open_at(&self.directory, ORIGINAL, libc::O_RDONLY | libc::O_NONBLOCK)
            .map_err(storage_error)?;
        check_generation(&stamp, &fresh).map_err(storage_error)?;
        if read_password_payload(&fresh, password)?.as_slice() != self.source.bytes() {
            return Err(INVALID.into());
        }
        check_generation(&stamp, &fresh).map_err(storage_error)?;
        Ok(stamp)
    }
}

#[cfg(test)]
#[path = "profile_migration_fixture.rs"]
mod tests;
