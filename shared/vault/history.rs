use super::*;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

#[path = "history/scan.rs"]
pub(super) mod scan;

/// A cleanup failure does not mean the vault save failed.
pub struct SnapshotSave {
    pub snapshot: Option<PathBuf>,
    /// True when rotation was attempted and could not keep the configured limit.
    pub cleanup_incomplete: bool,
}

pub(super) const EVERY: Duration = Duration::from_secs(5 * 60);

impl ManagedSnapshot {
    pub(super) fn prefix(owner: &[u8; 16]) -> String {
        format!("auto-v1-{}-", URL_SAFE_NO_PAD.encode(owner))
    }

    pub(super) fn filename(&self) -> String {
        format!(
            "{}{}.slvault",
            Self::prefix(&self.owner),
            URL_SAFE_NO_PAD.encode(self.id)
        )
    }
}

impl UnlockedVault {
    fn backup_dir(&self) -> PathBuf {
        self.vault.path.with_file_name("backups")
    }

    fn backup_path(&self, name: String) -> Result<PathBuf> {
        let dir = self.backup_dir();
        match fs::symlink_metadata(&dir) {
            Ok(meta) if meta.is_dir() => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err("Expected a private backup directory, not a file or link.".into()),
        }
        Ok(dir.join(name))
    }

    pub(super) fn manual_backup_path(&self) -> Result<PathBuf> {
        self.backup_path(format!(
            "{}.slvault",
            URL_SAFE_NO_PAD.encode(random::<16>()?)
        ))
    }

    fn snapshot_owner(&self) -> Result<[u8; 16]> {
        let path = self.vault.path.canonicalize().map_err(|_| INVALID)?;
        let mut hash = Sha256::new();
        hash.update(b"SLV1:managed-v1:scope\0");
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            hash.update(b"unix\0");
            hash.update(path.as_os_str().as_bytes());
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            hash.update(b"windows-utf16le\0");
            for unit in path.as_os_str().encode_wide() {
                hash.update(unit.to_le_bytes());
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            hash.update(b"other\0");
            hash.update(path.as_os_str().as_encoded_bytes());
        }
        // A pathname namespace is not proof of lineage. A different data
        // key at this path cannot authenticate existing managed records;
        // cleanup will refuse to remove anything rather than guess ownership.
        Ok(hash.finalize()[..16].try_into().expect("128-bit owner"))
    }

    /// Write an authenticated prior generation at most once per interval per
    /// unlock, then keep ten managed generations. Use a trusted settings folder.
    pub fn save_with_snapshots(&mut self, data: &[u8]) -> Result<SnapshotSave> {
        if self.last_snapshot.is_some_and(|at| at.elapsed() < EVERY) {
            self.save(data)?;
            return Ok(SnapshotSave {
                snapshot: None,
                cleanup_incomplete: false,
            });
        }
        self.save_snapshotted(data, random()?)
    }

    fn save_snapshotted(&mut self, data: &[u8], id: [u8; 16]) -> Result<SnapshotSave> {
        scan::check_snapshot_directory(&self.backup_dir())
            .map_err(|_| "Expected a private backup directory, not a file or link.")?;
        let managed = ManagedSnapshot {
            owner: self.snapshot_owner()?,
            id,
        };
        let path = self.backup_path(managed.filename())?;
        let _guard = self.save_inner(
            data,
            Some(file::Backup {
                path: &path,
                managed: Some(managed),
            }),
        )?;
        self.last_snapshot = Some(Instant::now());
        let cleanup_incomplete = self
            .trim_snapshots(managed, &path, scan::Limits::DEFAULT)
            .is_err();
        Ok(SnapshotSave {
            snapshot: Some(path),
            cleanup_incomplete,
        })
    }
}

#[cfg(test)]
#[path = "history/tests.rs"]
mod tests;
