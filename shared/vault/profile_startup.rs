use super::{
    migration_entry_absent, open_at, owned_directory, same_inode, unsafe_layout, vault_entry_absent, ProfileLease,
};
use std::{fs::File, io};

#[path = "profile_save.rs"]
mod save;
pub use save::{AutomaticSnapshot, ProtectedProfileSession, ProtectedRestoreSource, ProtectedRevision, ProtectedRollback, ProtectedSnapshotOutcome};

/// Descriptor-bound admission for a cooperating Linux launcher. An error
/// means unknown/blocked, never permission to read a legacy fallback.
pub enum ColdProfile {
    Inactive(InactiveProfileLease),
    Protected(ProtectedProfileLease),
}

/// Keeps the shared root reservation and, when present, the legacy profile
/// reservation alive while the caller uses its ordinary unactivated route.
pub struct InactiveProfileLease {
    _root: File,
    _profile: Option<File>,
}

/// Keeps the shared root reservation and the exclusive active profile lease
/// alive while a caller uses its protected settings.
pub struct ProtectedProfileLease {
    root: File,
    active: ProfileLease,
}

fn profile_at(root: &File) -> io::Result<File> {
    let directory = open_at(root, c"server-launcher", libc::O_RDONLY | libc::O_DIRECTORY)?;
    owned_directory(&directory)?;
    Ok(directory)
}

impl ColdProfile {
    /// `current_root` is a fresh owned descriptor from a trusted resolver;
    /// match it to the original trusted root before classifying anything.
    /// All cooperating publish/activation routes must reserve the same root
    /// inode. This does not resolve ambient paths, create a directory, or
    /// exclude older executables and other noncooperating programs.
    pub fn open(trusted_root: &File, current_root: File) -> io::Result<Self> {
        let trusted = owned_directory(trusted_root)?;
        same_inode(&trusted, &owned_directory(&current_root)?)?;
        let root = open_at(&current_root, c".", libc::O_RDONLY | libc::O_DIRECTORY)?;
        root.try_lock_shared().map_err(io::Error::from)?;
        same_inode(&trusted, &owned_directory(&root)?)?;
        let profile = match profile_at(&root) {
            Ok(profile) => profile,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                same_inode(&trusted, &owned_directory(&root)?)?;
                if !matches!(profile_at(&root), Err(error) if error.kind() == io::ErrorKind::NotFound)
                {
                    return Err(unsafe_layout());
                }
                return Ok(Self::Inactive(InactiveProfileLease {
                    _root: root,
                    _profile: None,
                }));
            }
            Err(error) => return Err(error),
        };

        if !migration_entry_absent(&profile)? {
            return Err(unsafe_layout());
        }
        if vault_entry_absent(&profile)? {
            profile.try_lock_shared().map_err(io::Error::from)?;
            same_inode(
                &owned_directory(&profile)?,
                &owned_directory(&profile_at(&root)?)?,
            )?;
            if !migration_entry_absent(&profile)? || !vault_entry_absent(&profile)? {
                return Err(unsafe_layout());
            }
            same_inode(&trusted, &owned_directory(&root)?)?;
            return Ok(Self::Inactive(InactiveProfileLease {
                _root: root,
                _profile: Some(profile),
            }));
        }

        let active = ProfileLease::try_acquire(&profile)?;
        active.recheck(&profile_at(&root)?)?;
        same_inode(&trusted, &owned_directory(&root)?)?;
        Ok(Self::Protected(ProtectedProfileLease { root, active }))
    }
}
