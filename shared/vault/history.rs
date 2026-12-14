use super::*;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(5 * 60);
const KEEP: usize = 10;

/// A cleanup failure does not mean the vault save failed.
pub struct SnapshotSave {
    pub snapshot: Option<PathBuf>,
    /// True when rotation was attempted and could not keep the configured limit.
    pub cleanup_incomplete: bool,
}

impl UnlockedVault {
    fn backup_dir(&self) -> PathBuf {
        self.vault.path.with_file_name("backups")
    }

    pub(super) fn backup_path(&self, prefix: &str) -> Result<PathBuf> {
        let dir = self.backup_dir();
        if fs::symlink_metadata(&dir).is_ok_and(|m| !m.is_dir()) {
            return Err("Expected a private backup directory, not a file or link.".into());
        }
        Ok(dir.join(format!("{prefix}{}.slvault", URL_SAFE_NO_PAD.encode(random::<16>()?))))
    }

    /// Write an authenticated prior generation at most once per interval per
    /// unlock, then keep ten managed generations. Use a trusted settings folder.
    pub fn save_with_snapshots(&mut self, data: &[u8]) -> Result<SnapshotSave> {
        if self.last_snapshot.is_some_and(|at| at.elapsed() < EVERY) {
            self.save(data)?;
            return Ok(SnapshotSave { snapshot: None, cleanup_incomplete: false });
        }
        self.save_snapshotted(data)
    }

    pub(super) fn save_snapshotted(&mut self, data: &[u8]) -> Result<SnapshotSave> {
        // Several vaults can share a folder; match this vault's name and its DEK.
        let name = self.vault.path.file_name().ok_or(INVALID)?;
        let name_hash = Sha256::digest(name.as_encoded_bytes());
        let prefix = format!("auto-{}-", URL_SAFE_NO_PAD.encode(&name_hash[..16]));
        let path = self.backup_path(&prefix)?;
        self.save_inner(data, Some(&path))?;
        self.last_snapshot = Some(Instant::now());
        let cleanup_incomplete = self.trim_snapshots(&prefix, &path).is_err();
        Ok(SnapshotSave { snapshot: Some(path), cleanup_incomplete })
    }

    fn trim_snapshots(&self, prefix: &str, current: &Path) -> std::io::Result<()> {
        let _guard = file::writer_guard(&self.vault.path).map_err(std::io::Error::other)?;
        let dir = self.backup_dir();
        let metadata = fs::symlink_metadata(&dir)?;
        if !metadata.is_dir() {
            return Err(std::io::Error::other("Not a regular backup directory."));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err(std::io::Error::other("Backup directory must be private."));
            }
        }

        let mut verified = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(|s| s.strip_prefix(prefix))
                .and_then(|s| s.strip_suffix(".slvault")) else { continue; };
            let path = entry.path();
            if path == current || id.len() != 22 || URL_SAFE_NO_PAD.decode_slice(id, &mut [0; 16]) != Ok(16) {
                continue;
            }
            let meta = fs::symlink_metadata(&path)?;
            if meta.is_file() && Vault::open(&path).and_then(|v| v.verify(&self.key)).is_ok() {
                verified.push((meta.modified()?, path));
            }
        }
        verified.sort_unstable();
        let excess = verified.len().saturating_sub(KEEP - 1);
        // The freshly created generation stays even if the system clock moved.
        for (_, path) in verified.into_iter().take(excess) {
            fs::remove_file(path)?;
        }
        Ok(())
    }
}
