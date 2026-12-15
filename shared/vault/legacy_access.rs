//! Reader/writer fence for historical Linux settings locations. This is not
//! authority to use an encrypted profile: only ConfigRoot can establish that.
use super::{unsafe_layout, vault_entry_absent};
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
    if !vault_entry_absent(&directory)? {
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
