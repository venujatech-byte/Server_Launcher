use super::super::super::{
    check_generation, open_at, private_directory, private_file, same_inode, unsafe_layout,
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
    os::fd::{AsRawFd, FromRawFd},
};
use zeroize::Zeroizing;

const DIRECTORY: &CStr = c".launcher-vault";
const PRIMARY: &CStr = c"settings.slvault";
const MARKER: &CStr = c"active.v1";

fn storage_error(error: io::Error) -> String {
    error.to_string()
}

/// An unpublished encrypted generation under the source's exclusive lease.
/// Dropping this handle, including after an error, leaves any staged data
/// alone. An interrupted layout is not eligible for legacy fallback.
pub struct StagedActivation<'source, 'lease> {
    source: &'source PinnedLegacySource<'lease>,
    candidate: Zeroizing<Vec<u8>>,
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
        if unsafe { libc::mkdirat(profile.as_raw_fd(), DIRECTORY.as_ptr(), 0o700) } != 0 {
            return Err("Could not reserve a new vault directory.".into());
        }
        let directory = open_at(profile, DIRECTORY, libc::O_RDONLY | libc::O_DIRECTORY)
            .map_err(storage_error)?;
        private_directory(&directory).map_err(storage_error)?;
        // First make the orphan state durable. Any later failure leaves
        // this directory in place so the inactive guard cannot restart.
        directory
            .sync_all()
            .and_then(|()| profile.sync_all())
            .map_err(|_| "Could not sync the reserved vault directory.")?;

        let mut file = create_private(&directory, PRIMARY).map_err(storage_error)?;
        write_envelope(&mut file, &header, &body, &key)?;
        file.sync_all()
            .and_then(|()| directory.sync_all())
            .map_err(|_| "Could not sync the staged vault.")?;
        let generation = private_file(&file).map_err(storage_error)?;
        let staged = StagedActivation {
            source: self,
            candidate,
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
            DIRECTORY,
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

        let marker = create_private(&self.directory, MARKER)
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
        self.source.lease.confirm_publication();
        Ok(())
    }
}

fn create_private(directory: &File, name: &CStr) -> io::Result<File> {
    // SAFETY: the owned directory is live, name is a fixed NUL-terminated
    // component and the variadic mode is provided for O_CREAT.
    let fd = unsafe {
        libc::openat(
            directory.as_raw_fd(),
            name.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o600 as libc::mode_t,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openat returned a fresh uniquely owned descriptor.
    let file = unsafe { File::from_raw_fd(fd) };
    private_file(&file)?;
    Ok(file)
}
