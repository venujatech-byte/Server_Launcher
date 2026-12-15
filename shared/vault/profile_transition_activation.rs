use super::super::super::{
    check_generation, create_private_at, open_at, private_directory, private_file, same_inode,
    unsafe_layout,
};
use super::PinnedLegacySource;
use crate::vault::{
    file::{read_password_payload, write_envelope},
    new_password_contents, Result, INVALID,
};
use std::{
    ffi::CStr,
    fs::{File, Metadata},
    io,
    os::fd::AsRawFd,
};
use zeroize::Zeroizing;

#[path = "profile_migration.rs"]
mod migration;
pub use migration::ReviewedMigration;

const DIRECTORY: &CStr = c".launcher-vault";
const PRIMARY: &CStr = c"settings.slvault";
const MARKER: &CStr = c"active.v1";

fn storage_error(error: io::Error) -> String {
    error.to_string()
}

/// An unpublished encrypted generation under the source's exclusive lease.
/// Dropping this handle, including after an error, leaves any staged data
/// alone. An interrupted active layout is never a legacy fallback. A
/// reviewed migration stages outside the active name until fully verified.
pub struct StagedActivation<'source, 'lease> {
    source: &'source PinnedLegacySource<'lease>,
    candidate: Zeroizing<Vec<u8>>,
    name: &'static CStr,
    directory: File,
    file: File,
    generation: Metadata,
}

impl<'lease> PinnedLegacySource<'lease> {
    /// Stage an admitted payload without publishing the marker. The caller
    /// must hold an exclusive trusted config-root reservation as well as the
    /// source's profile reservation. No pathname or writable handle escapes.
    pub fn stage_activation<'source>(
        &'source self,
        config_home: &File,
        password: &str,
        admit: impl FnOnce(&[u8]) -> Result<Zeroizing<Vec<u8>>>,
    ) -> Result<StagedActivation<'source, 'lease>> {
        self.stage_at(config_home, DIRECTORY, password, admit)
    }

    fn stage_at<'source>(
        &'source self,
        config_home: &File,
        name: &'static CStr,
        password: &str,
        admit: impl FnOnce(&[u8]) -> Result<Zeroizing<Vec<u8>>>,
    ) -> Result<StagedActivation<'source, 'lease>> {
        if !matches!(self.lease.intent, super::super::ProfileTransitionIntent::ReserveActivation) {
            return Err(INVALID.into());
        }
        self.recheck(config_home).map_err(storage_error)?;
        self.lease
            .require_inactive_layout()
            .map_err(storage_error)?;
        let candidate = admit(self.bytes())?;
        let (header, body, key) = new_password_contents(password, &candidate)?;
        self.recheck(config_home).map_err(storage_error)?;

        self.lease
            .require_inactive_layout()
            .map_err(storage_error)?;
        self.lease.begin_publication().map_err(storage_error)?;
        let profile = &self.lease.profile;
        // SAFETY: the owned parent descriptor is live and the name is a
        // fixed NUL-terminated single component. mkdirat never replaces it.
        if unsafe { libc::mkdirat(profile.as_raw_fd(), name.as_ptr(), 0o700) } != 0 {
            return Err("Could not reserve a new vault directory.".into());
        }
        let directory = open_at(profile, name, libc::O_RDONLY | libc::O_DIRECTORY)
            .map_err(storage_error)?;
        private_directory(&directory).map_err(storage_error)?;
        // First make the reserved state durable. A partial active name
        // fails closed. A pending review never replaces the legacy source.
        directory
            .sync_all()
            .and_then(|()| profile.sync_all())
            .map_err(|_| "Could not sync the reserved vault directory.")?;

        let mut file = create_private_at(&directory, PRIMARY).map_err(storage_error)?;
        write_envelope(&mut file, &header, &body, &key)?;
        file.sync_all()
            .and_then(|()| directory.sync_all())
            .map_err(|_| "Could not sync the staged vault.")?;
        let generation = private_file(&file).map_err(storage_error)?;
        let staged = StagedActivation {
            source: self,
            candidate,
            name,
            directory,
            file,
            generation,
        };
        staged.recheck().map_err(storage_error)?;
        Ok(staged)
    }
}

impl StagedActivation<'_, '_> {
    fn recheck(&self) -> io::Result<()> {
        let current = open_at(
            &self.source.lease.profile,
            self.name,
            libc::O_PATH | libc::O_DIRECTORY,
        )?;
        same_inode(
            &private_directory(&self.directory)?,
            &private_directory(&current)?,
        )?;
        let entry = open_at(&self.directory, PRIMARY, libc::O_PATH)?;
        check_generation(&self.generation, &entry)?;
        check_generation(&self.generation, &self.file)
    }

    /// Independently authenticate the exact encrypted generation and publish
    /// its empty marker last. Any failure returns no active lease and makes
    /// no attempt to remove or replace files. A marker sync error is
    /// ambiguous: reopen under the protected route rather than retry/fallback.
    /// On success, the caller can promote the original profile reservation.
    pub fn publish(self, config_home: &File, password: &str) -> Result<()> {
        self.publish_checked(config_home, password, |_| Ok(()))
    }

    fn publish_checked(
        mut self,
        config_home: &File,
        password: &str,
        verify: impl FnOnce(&Self) -> io::Result<()>,
    ) -> Result<()> {
        self.source.recheck(config_home).map_err(storage_error)?;
        self.recheck().map_err(storage_error)?;
        let fresh = open_at(&self.directory, PRIMARY, libc::O_RDONLY | libc::O_NONBLOCK)
            .map_err(storage_error)?;
        check_generation(&self.generation, &fresh).map_err(storage_error)?;
        if read_password_payload(&fresh, password)? != self.candidate {
            return Err(INVALID.into());
        }
        check_generation(&self.generation, &fresh).map_err(storage_error)?;
        self.source.recheck(config_home).map_err(storage_error)?;
        self.recheck().map_err(storage_error)?;

        let marker = create_private_at(&self.directory, MARKER)
            .map_err(|_| "Could not publish a new vault marker. Reopen before continuing.")?;
        let confirm = || -> io::Result<()> {
            marker.sync_all()?;
            self.directory.sync_all()?;
            let observed = open_at(&self.directory, MARKER, libc::O_PATH)?;
            let marker_generation = private_file(&marker)?;
            if marker_generation.len() != 0 {
                return Err(unsafe_layout());
            }
            check_generation(&marker_generation, &observed)?;
            self.source.recheck(config_home)?;
            self.recheck()
        };
        confirm()
            .map_err(|_| "Vault marker publication is uncertain. Reopen before continuing.")?;
        if self.name != DIRECTORY {
            verify(&self).map_err(storage_error)?;
            self.source.recheck(config_home).map_err(storage_error)?;
            self.recheck().map_err(storage_error)?;
            let profile = &self.source.lease.profile;
            let parent = profile.as_raw_fd();
            // SAFETY: both fixed components belong to the held profile;
            // never overwrite an existing or concurrently created layout.
            if unsafe { libc::renameat2(parent, self.name.as_ptr(), parent, DIRECTORY.as_ptr(), libc::RENAME_NOREPLACE) } != 0 {
                return Err("Could not publish protection. The original was retained.".into());
            }
            self.name = DIRECTORY;
            let current = || -> io::Result<()> {
                profile.sync_all()?;
                self.recheck()?;
                let observed = open_at(&self.directory, MARKER, libc::O_PATH)?;
                check_generation(&private_file(&marker)?, &observed)?;
                self.source.recheck(config_home)
            };
            current().map_err(|_| "Protection publication is uncertain. Reopen before continuing.")?;
        }
        self.source.lease.confirm_publication();
        Ok(())
    }
}
