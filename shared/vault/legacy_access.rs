//! Reader/writer fence for historical Linux settings locations. This is not
//! authority to use an encrypted profile: only ConfigRoot can establish that.
use super::{migration_entry_absent, unsafe_layout, vault_entry_absent};
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

/// Retain the shared reservation through the entire read or atomic save.
/// Existing file aliases still refer to the historical target, so guard
/// its directory too. Never follow a link to decide a vault is absent.
pub struct LegacyAccess {
    _directory: File,
    _linked: Option<File>,
}

impl LegacyAccess {
    /// Only called for an actual save. A new canonical profile must be
    /// private from creation. Never chmod existing or aliased directories.
    pub fn for_save(path: &Path) -> io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        if let Some(access) = Self::reserve(path)? {
            return Ok(access);
        }
        let directory = path.parent().ok_or_else(unsafe_layout)?;
        if path.ends_with("server-launcher/servers.json") {
            if let Some(parent) = directory.parent() {
                fs::create_dir_all(parent)?;
            }
            match fs::DirBuilder::new().mode(0o700).create(directory) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        } else {
            fs::create_dir_all(directory)?;
        }
        Self::reserve(path)?.ok_or_else(unsafe_layout)
    }

    /// None means that the parent directory is absent. Do not then try
    /// the same name without a fresh reservation: an activation can race it.
    pub fn reserve(path: &Path) -> io::Result<Option<Self>> {
        let Some(directory) = reserve_parent(path)? else {
            return Ok(None);
        };
        let linked = match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_symlink() => match fs::canonicalize(path) {
                Ok(target) => Some(reserve_parent(&target)?.ok_or_else(unsafe_layout)?),
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error),
            },
            Ok(_) => None,
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        Ok(Some(Self {
            _directory: directory,
            _linked: linked,
        }))
    }
}

fn reserve_parent(path: &Path) -> io::Result<Option<File>> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let directory = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY)
        .open(parent)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    directory.try_lock_shared().map_err(io::Error::from)?;
    if !migration_entry_absent(&directory)? || !vault_entry_absent(&directory)? {
        return Err(unsafe_layout());
    }
    Ok(Some(directory))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn inactive_access_holds_both_alias_and_destination_until_drop() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let original = a.path().join("servers.json");
        let alias = b.path().join("servers.json");
        let first = File::open(a.path()).unwrap();
        let second = File::open(b.path()).unwrap();
        fs::write(&original, b"untouched").unwrap();
        symlink(&original, &alias).unwrap();
        let access = LegacyAccess::reserve(&alias).unwrap().unwrap();
        for directory in [&first, &second] {
            assert_eq!(
                io::Error::from(directory.try_lock().unwrap_err()).kind(),
                io::ErrorKind::WouldBlock
            );
        }
        drop(access);
        first.try_lock().unwrap();
        second.try_lock().unwrap();
        assert!(LegacyAccess::reserve(&original).is_err());
        drop((first, second));
        symlink("missing", a.path().join(".launcher-vault")).unwrap();
        assert!(LegacyAccess::reserve(&alias).is_err());
        assert!(LegacyAccess::reserve(&original).is_err());
        assert_eq!(fs::read(original).unwrap(), b"untouched");
    }

    #[test]
    fn save_never_relaxes_or_tightens_existing_modes_or_mutates_a_blocking_file() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let original = home.path().join("server-launcher");
        fs::create_dir(&original).unwrap();
        fs::set_permissions(&original, fs::Permissions::from_mode(0o755)).unwrap();
        let path = original.join("servers.json");
        fs::write(&path, b"not rewritten").unwrap();
        drop(LegacyAccess::for_save(&path).unwrap());
        assert_eq!(fs::metadata(&original).unwrap().permissions().mode() & 0o777, 0o755);
        assert_eq!(fs::read(&path).unwrap(), b"not rewritten");
        let blocked = home.path().join("blocked");
        fs::write(&blocked, b"not a directory").unwrap();
        assert!(LegacyAccess::for_save(&blocked.join("server-launcher/servers.json")).is_err());
        assert_eq!(fs::read(&blocked).unwrap(), b"not a directory");
    }

    #[test]
    fn absent_or_incomplete_profile_never_grants_unreserved_io() {
        let home = tempfile::tempdir().unwrap();
        let profile = home.path().join("server-launcher");
        let path = profile.join("servers.json");
        assert!(LegacyAccess::reserve(&path).unwrap().is_none());
        assert!(!profile.exists());
        fs::create_dir(&profile).unwrap();
        assert!(LegacyAccess::reserve(&path).unwrap().is_some());
        let namespace = profile.join(".launcher-vault");
        fs::create_dir(&namespace).unwrap();
        assert!(LegacyAccess::reserve(&path).is_err());
        fs::write(namespace.join("active.v1"), []).unwrap();
        fs::write(namespace.join("settings.slvault"), b"synthetic").unwrap();
        assert!(LegacyAccess::reserve(&path).is_err());
    }
}
