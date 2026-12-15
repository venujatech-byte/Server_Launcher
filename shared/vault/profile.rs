//! Profile metadata, advisory leases and descriptor-bound reads.
use std::{io, path::Path};

#[cfg(target_os = "linux")]
#[path = "profile_lease.rs"]
mod lease;
#[cfg(target_os = "linux")]
pub use lease::LegacyAccess;
#[cfg(target_os = "linux")]
pub use lease::{
    linux_config_home, AutomaticSnapshot, ColdProfile, ConfigRoot, ConfigRootResolution, InactiveProfileLease,
    PinnedLegacySource, ProfileLease, ProfileTransitionIntent, ReviewedMigration,
    ProfileTransitionLease, ProtectedProfileLease, ProtectedProfileSession, ProtectedRestoreSource,
    ProtectedRevision, ProtectedRollback, ProtectedSnapshotOutcome, StagedActivation,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileStorage {
    Inactive,
    /// The expected layout exists. It is not yet authenticated or held open.
    Present,
}

/// Inspect only the absolute per-user configuration path supplied by the
/// caller. This is not a lease: recheck after acquiring a profile lease,
/// before taking any action. Do not pass imports or a CWD fallback.
#[cfg(unix)]
pub fn inspect(path: &Path) -> io::Result<ProfileStorage> {
    use std::{fs, os::unix::fs::MetadataExt, path::Component};

    fn invalid() -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, "Private vault layout is unavailable or unsafe.")
    }

    fn metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
        match fs::symlink_metadata(path) {
            Ok(value) => Ok(Some(value)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    if !path.is_absolute()
        || path.file_name().is_none_or(|name| name != "servers.json")
        || path.components().any(|part| part == Component::ParentDir)
    {
        return Err(invalid());
    }
    let profile = path.parent().ok_or_else(invalid)?;
    // SAFETY: geteuid has no arguments and reads the process effective UID.
    let uid = unsafe { libc::geteuid() };
    let parents: Vec<_> = profile.ancestors().collect();
    for dir in parents.into_iter().rev() {
        let Some(meta) = metadata(dir)? else { return Ok(ProfileStorage::Inactive) };
        // Permit a root-owned sticky ancestor, such as /tmp, but require
        // the profile itself to be owned by the caller and not peer-writable.
        let sticky_root = meta.uid() == 0 && meta.mode() & 0o1000 != 0;
        if !meta.is_dir()
            || (meta.uid() != 0 && meta.uid() != uid)
            || (meta.mode() & 0o022 != 0 && !sticky_root)
            || (dir == profile && (meta.uid() != uid || meta.mode() & 0o022 != 0))
        {
            return Err(invalid());
        }
    }

    let vault = profile.join(".launcher-vault");
    let Some(meta) = metadata(&vault)? else { return Ok(ProfileStorage::Inactive) };
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o7777 != 0o700 {
        return Err(invalid());
    }
    let private_file = |name: &str| -> io::Result<fs::Metadata> {
        let meta = metadata(&vault.join(name))?.ok_or_else(invalid)?;
        if !meta.is_file() || meta.uid() != uid || meta.mode() & 0o7777 != 0o600 || meta.nlink() != 1 {
            return Err(invalid());
        }
        Ok(meta)
    };
    if private_file("active.v1")?.len() != 0 || private_file("settings.slvault")?.len() == 0 {
        return Err(invalid());
    }
    Ok(ProfileStorage::Present)
}

/// Windows ACL and reparse handling require a separate native proof.
#[cfg(not(unix))]
pub fn inspect(_path: &Path) -> io::Result<ProfileStorage> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "Private vault profile inspection is not verified on this platform."))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{
        fs, io::Write,
        os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt, symlink},
        path::PathBuf,
    };

    fn profile() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let canonical = temp.path().canonicalize().unwrap();
        (temp, canonical)
    }

    fn write(path: &Path, bytes: &[u8]) {
        fs::OpenOptions::new().create_new(true).write(true).mode(0o600)
            .open(path).unwrap().write_all(bytes).unwrap();
    }

    #[test]
    fn absent_layout_does_not_create_paths_or_open_legacy_settings() {
        let (_temp, dir) = profile();
        let missing = dir.join("missing");
        assert_eq!(inspect(&missing.join("servers.json")).unwrap(), ProfileStorage::Inactive);
        assert!(!missing.exists());
        let legacy = dir.join("servers.json");
        symlink("nonexistent legacy fixture", &legacy).unwrap();
        assert_eq!(inspect(&legacy).unwrap(), ProfileStorage::Inactive);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        assert!(fs::symlink_metadata(&legacy).unwrap().file_type().is_symlink());
        assert!(inspect(Path::new("servers.json")).is_err());
    }

    #[test]
    fn layout_is_present_only_when_complete_and_private_without_mutating_bytes() {
        let (_temp, dir) = profile();
        let legacy = dir.join("servers.json");
        write(&legacy, b"legacy fixture");
        let vault = dir.join(".launcher-vault");
        fs::DirBuilder::new().mode(0o700).create(&vault).unwrap();
        assert!(inspect(&legacy).is_err());
        let marker = vault.join("active.v1");
        write(&marker, b"");
        assert!(inspect(&legacy).is_err());
        let data = vault.join("settings.slvault");
        // Metadata only: these bytes are not an authenticated envelope.
        write(&data, b"ciphertext fixture");
        assert_eq!(inspect(&legacy).unwrap(), ProfileStorage::Present);
        assert_eq!(fs::read(&legacy).unwrap(), b"legacy fixture");
        assert_eq!(fs::read(&data).unwrap(), b"ciphertext fixture");
        assert_eq!(fs::metadata(&marker).unwrap().len(), 0);
        assert_eq!(fs::read_dir(&vault).unwrap().count(), 2);
        fs::set_permissions(&data, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(inspect(&legacy).is_err());
        assert_eq!(fs::metadata(&data).unwrap().permissions().mode() & 0o777, 0o644);
    }

    #[test]
    fn linked_artifacts_and_parents_fail_closed() {
        let (_temp, dir) = profile();
        let outer = dir.join("real");
        fs::DirBuilder::new().mode(0o700).create(&outer).unwrap();
        let alias = dir.join("alias");
        symlink(&outer, &alias).unwrap();
        assert!(inspect(&alias.join("servers.json")).is_err());
        let vault = outer.join(".launcher-vault");
        fs::DirBuilder::new().mode(0o700).create(&vault).unwrap();
        write(&vault.join("active.v1"), b"");
        let reference = dir.join("unrelated");
        write(&reference, b"untouched");
        let primary = vault.join("settings.slvault");
        symlink(&reference, &primary).unwrap();
        assert!(inspect(&outer.join("servers.json")).is_err());
        fs::remove_file(&primary).unwrap();
        fs::hard_link(&reference, &primary).unwrap();
        assert!(inspect(&outer.join("servers.json")).is_err());
        assert_eq!(fs::read(reference).unwrap(), b"untouched");
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "profile_lease_fixture.rs"]
mod profile_lease_fixture;
