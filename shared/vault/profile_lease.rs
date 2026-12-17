use super::super::{
    file::{read_password_payload, MAX_ENVELOPE_LEN},
    Result, INVALID,
};
use std::{
    ffi::CStr,
    fs::{File, Metadata},
    io,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::MetadataExt,
    },
};
use zeroize::Zeroizing;

#[path = "legacy_access.rs"]
mod legacy_access;
pub use legacy_access::LegacyAccess;

#[path = "config_root.rs"]
mod config_root;
pub use config_root::{linux_config_home, ConfigRoot, ConfigRootResolution};

#[path = "profile_transition.rs"]
mod transition;
pub use transition::{PinnedLegacySource, ProfileTransitionIntent, ProfileTransitionLease, ReviewedMigration, StagedActivation};

#[path = "profile_startup.rs"]
mod startup;
pub use startup::{
    AutomaticSnapshot, ColdProfile, InactiveProfileLease, ProtectedProfileLease, ProtectedProfileSession,
    ProtectedRestoreSource, ProtectedRevision, ProtectedRollback, ProtectedSnapshotOutcome,
};

/// Advisory Linux lease on an existing private profile directory object.
///
/// Only coordinates cooperating holders of that directory inode. Use on a
/// trusted local filesystem with exclusive advisory directory locks; remote
/// and distributed filesystems are not covered. The caller must supply a
/// trusted, already-open directory; this API does not resolve a
/// profile pathname or make an unlocked pathname safe. Acquiring a lease
/// neither creates storage nor reads or modifies vault contents.
pub struct ProfileLease {
    directory: File,
    layout: Layout,
}

struct Layout {
    vault: File,
    marker: File,
    data: File,
}

impl ProfileLease {
    /// Acquire without waiting. The supplied directory must have mode 0700
    /// and already contain the complete private vault layout. No lock file
    /// is created: the held descriptor locks the directory inode itself.
    /// CLOEXEC prevents inheritance across exec, not a temporary hold by a
    /// just-forked process before it execs; contention always fails closed.
    pub fn try_acquire(directory: &File) -> io::Result<Self> {
        let original = private_directory(directory)?;
        // Reopen rather than clone: contenders must not share the caller's
        // open file description, even if given the very same descriptor.
        let held = open_at(directory, c".", libc::O_RDONLY | libc::O_DIRECTORY)?;
        same_inode(&original, &private_directory(&held)?)?;
        held.try_lock().map_err(io::Error::from)?;
        let lease = Self::from_locked_directory(held)?;
        lease.recheck(directory)?;
        Ok(lease)
    }

    fn from_locked_directory(directory: File) -> io::Result<Self> {
        Ok(Self {
            layout: Layout::open(&directory)?,
            directory,
        })
    }

    /// Validate the held inode and the current layout against a freshly and
    /// safely resolved profile directory descriptor. Any name replacement
    /// or lost privacy invalidates this lease for subsequent use.
    ///
    /// This is a recheck, not protection against same-UID processes bypassing
    /// the lease. Future callers must keep their own I/O descriptor-relative.
    pub fn recheck(&self, directory: &File) -> io::Result<()> {
        let current = self.checked_layout(directory)?;
        same_inode(&self.layout.data.metadata()?, &current.data.metadata()?)
    }

    fn checked_layout(&self, directory: &File) -> io::Result<Layout> {
        same_inode(
            &private_directory(&self.directory)?,
            &private_directory(directory)?,
        )?;
        let current = Layout::open(&self.directory)?;
        for (pinned, observed) in [
            (&self.layout.vault, &current.vault),
            (&self.layout.marker, &current.marker),
        ] {
            same_inode(&pinned.metadata()?, &observed.metadata()?)?;
        }
        Ok(current)
    }

    /// Read and authenticate one SLV1 password envelope without exposing a
    /// mutable session, consulting another credential provider, or reading
    /// legacy settings. This authenticates bytes, not the application schema.
    ///
    /// Supply the same kind of trusted current directory descriptor required
    /// by `recheck`. This neither resolves the profile path nor protects
    /// against writers that bypass the advisory lease.
    pub fn read_with_password(
        &self,
        directory: &File,
        password: &str,
    ) -> Result<Zeroizing<Vec<u8>>> {
        self.read_checked(directory, |file| read_password_payload(file, password))
    }

    fn read_checked<T>(
        &self,
        directory: &File,
        read: impl FnOnce(&File) -> Result<T>,
    ) -> Result<T> {
        let verify = |result: io::Result<()>| result.map_err(|_| INVALID);
        verify(self.recheck(directory))?;
        let expected = private_file(&self.layout.data).map_err(|_| INVALID)?;
        if expected.len() == 0 || expected.len() > MAX_ENVELOPE_LEN {
            return Err(INVALID.into());
        }
        // Open only this fixed component relative to the pinned vault directory.
        // O_NONBLOCK prevents a changed entry such as a FIFO from blocking open;
        // no bytes are read until the file is verified as the pinned regular inode.
        let file = open_at(
            &self.layout.vault,
            c"settings.slvault",
            libc::O_RDONLY | libc::O_NONBLOCK,
        )
        .map_err(|_| INVALID)?;
        verify(check_generation(&expected, &file))?;
        let data = read(&file)?;
        verify(self.recheck(directory))?;
        verify(check_generation(&expected, &file))?;
        Ok(data)
    }
}

fn check_generation(expected: &Metadata, file: &File) -> io::Result<()> {
    let actual = private_file(file)?;
    same_inode(expected, &actual)?;
    // Detect ordinary in-place writes as well as path replacement. Ignore
    // atime: reading is allowed to change it. This is not a same-UID guard.
    let generation = |m: &Metadata| {
        (
            m.len(),
            m.mtime(),
            m.mtime_nsec(),
            m.ctime(),
            m.ctime_nsec(),
        )
    };
    if generation(expected) != generation(&actual) {
        return Err(unsafe_layout());
    }
    Ok(())
}

impl Layout {
    fn open(directory: &File) -> io::Result<Self> {
        let vault = open_at(
            directory,
            c".launcher-vault",
            libc::O_PATH | libc::O_DIRECTORY,
        )?;
        private_directory(&vault)?;
        let marker = open_at(&vault, c"active.v1", libc::O_PATH)?;
        let data = open_at(&vault, c"settings.slvault", libc::O_PATH)?;
        if private_file(&marker)?.len() != 0 || private_file(&data)?.len() == 0 {
            return Err(unsafe_layout());
        }
        Ok(Self {
            vault,
            marker,
            data,
        })
    }
}

fn open_at(directory: &File, name: &CStr, flags: libc::c_int) -> io::Result<File> {
    // SAFETY: the directory is borrowed for the syscall and name is a
    // NUL-terminated single component. No create flags are supplied.
    let descriptor = unsafe {
        libc::openat(
            directory.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if descriptor < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openat returned a fresh, uniquely owned descriptor.
    Ok(unsafe { File::from_raw_fd(descriptor) })
}

fn create_private_at(directory: &File, name: &CStr) -> io::Result<File> {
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

// Restricted to normal admissions: the migration already owns and reviews
// its exclusively reserved stage. A crash must not silently reopen plaintext.
fn migration_entry_absent(profile: &File) -> io::Result<bool> {
    match open_at(profile, c".launcher-vault.preparing", libc::O_PATH) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error),
        Ok(_) => Ok(false),
    }
}

fn vault_entry_absent(profile: &File) -> io::Result<bool> {
    match open_at(profile, c".launcher-vault", libc::O_PATH) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error),
        // A link, a partial directory or any other entry is not inactive.
        Ok(_) => Ok(false),
    }
}

fn owned_directory(file: &File) -> io::Result<Metadata> {
    let metadata = file.metadata()?;
    // SAFETY: geteuid has no arguments.
    if !metadata.is_dir()
        || metadata.nlink() == 0
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o022 != 0
    {
        return Err(unsafe_layout());
    }
    Ok(metadata)
}

fn private_directory(file: &File) -> io::Result<Metadata> {
    let metadata = owned_directory(file)?;
    if metadata.mode() & 0o7777 != 0o700 {
        return Err(unsafe_layout());
    }
    Ok(metadata)
}

fn private_file(file: &File) -> io::Result<Metadata> {
    let metadata = file.metadata()?;
    // O_PATH | O_NOFOLLOW may return a descriptor of the symlink itself.
    // SAFETY: geteuid has no arguments.
    if !metadata.is_file()
        || metadata.nlink() != 1
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o7777 != 0o600
    {
        return Err(unsafe_layout());
    }
    Ok(metadata)
}

fn same_inode(original: &Metadata, current: &Metadata) -> io::Result<()> {
    if (original.dev(), original.ino()) != (current.dev(), current.ino()) {
        return Err(unsafe_layout());
    }
    Ok(())
}

fn unsafe_layout() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Private profile layout is unavailable or has changed.",
    )
}

#[cfg(test)]
#[path = "profile_lease_api_fixture.rs"]
mod tests;

#[cfg(test)]
#[path = "profile_unlock_fixture.rs"]
mod unlock_fixtures;
