use super::*;
use std::{
    io::{self, Read},
    time::SystemTime,
};

pub(in crate::vault) const KEEP: usize = 10;

#[derive(Clone, Copy)]
pub(in crate::vault) struct Limits {
    pub(in crate::vault) entries: usize,
    pub(in crate::vault) bytes: u64,
}

impl Limits {
    pub(in crate::vault) const DEFAULT: Self = Self {
        entries: 256,
        // Enough for a complete rotation of eleven 64 MiB envelopes.
        bytes: 768 * 1024 * 1024,
    };
}

fn invalid() -> io::Error {
    io::Error::other("Managed backup cleanup could not verify the complete set.")
}

#[derive(PartialEq, Eq)]
pub(in crate::vault) struct Stamp {
    pub(in crate::vault) len: u64,
    pub(in crate::vault) modified: SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64, i64, i64),
    #[cfg(windows)]
    created: u64,
}

impl Stamp {
    pub(in crate::vault) fn of(meta: &fs::Metadata) -> io::Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        #[cfg(windows)]
        use std::os::windows::fs::MetadataExt;

        #[cfg(unix)]
        {
            // SAFETY: geteuid takes no arguments.
            let mode = if meta.is_dir() { 0o700 } else { 0o600 };
            if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o7777 != mode {
                return Err(invalid());
            }
        }
        #[cfg(windows)]
        if meta.file_attributes() & 0x400 != 0 {
            // FILE_ATTRIBUTE_REPARSE_POINT
            return Err(invalid());
        }
        Ok(Self {
            len: meta.len(),
            modified: meta.modified()?,
            #[cfg(unix)]
            identity: (
                meta.dev(),
                meta.ino(),
                meta.mtime(),
                meta.mtime_nsec(),
                meta.ctime(),
                meta.ctime_nsec(),
            ),
            #[cfg(windows)]
            created: meta.creation_time(),
        })
    }
}

pub(in crate::vault) fn file_stamp(meta: &fs::Metadata) -> io::Result<Stamp> {
    if !meta.is_file() {
        return Err(invalid());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err(invalid());
        }
    }
    Stamp::of(meta)
}

fn directory_stamp(path: &Path) -> io::Result<Stamp> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() {
        return Err(invalid());
    }
    Stamp::of(&meta)
}

pub(super) fn check_snapshot_directory(path: &Path) -> io::Result<()> {
    match directory_stamp(path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[derive(PartialEq, Eq)]
struct Candidate {
    path: PathBuf,
    stamp: Stamp,
    tag: [u8; 16],
    body_hash: [u8; 32],
}

fn stable_read(path: &Path, remaining: &mut u64) -> io::Result<(file::Envelope, Stamp)> {
    let before = file_stamp(&fs::symlink_metadata(path)?)?;
    let file = file::input_file(path).map_err(io::Error::other)?;
    if file_stamp(&file.metadata()?)? != before || before.len > file::MAX_ENVELOPE_LEN {
        return Err(invalid());
    }
    *remaining = remaining.checked_sub(before.len).ok_or_else(invalid)?;
    let mut reader = (&file).take(before.len);
    let envelope = file::read_envelope(&mut reader).map_err(io::Error::other)?;
    if reader.limit() != 0
        || file_stamp(&file.metadata()?)? != before
        || file_stamp(&fs::symlink_metadata(path)?)? != before
    {
        return Err(invalid());
    }
    Ok((envelope, before))
}

pub(in crate::vault) fn managed_id(name: &std::ffi::OsStr, prefix: &str) -> Option<[u8; 16]> {
    let id = name
        .to_str()?
        .strip_prefix(prefix)?
        .strip_suffix(".slvault")?;
    if id.len() != 22 {
        return None;
    }
    let bytes: [u8; 16] = URL_SAFE_NO_PAD.decode(id).ok()?.try_into().ok()?;
    (URL_SAFE_NO_PAD.encode(bytes) == id).then_some(bytes)
}

fn scan(dir: &Path, owner: [u8; 16], key: &Key, limits: Limits) -> io::Result<Vec<Candidate>> {
    let prefix = ManagedSnapshot::prefix(&owner);
    let mut remaining = limits.bytes;
    let mut candidates = Vec::new();
    for (index, entry) in fs::read_dir(dir)?.enumerate() {
        if index >= limits.entries {
            return Err(invalid());
        }
        let entry = entry?;
        let Some(id) = managed_id(&entry.file_name(), &prefix) else {
            continue;
        };
        let path = entry.path();
        let (envelope, stamp) = stable_read(&path, &mut remaining)?;
        if envelope.header.managed_v1 != Some(ManagedSnapshot { owner, id }) {
            // A readable untagged, wrong-role, or renamed backup is not ours to remove.
            continue;
        }
        authenticate_payload(&envelope.header, &envelope.tag, &envelope.body, key)
            .map_err(io::Error::other)?;
        candidates.push(Candidate {
            path,
            stamp,
            tag: envelope.tag,
            body_hash: Sha256::digest(&envelope.body).into(),
        });
    }
    candidates
        .sort_unstable_by(|a, b| (&a.stamp.modified, &a.path).cmp(&(&b.stamp.modified, &b.path)));
    Ok(candidates)
}

impl UnlockedVault {
    // Only called while holding the same writer guard used to publish both
    // the snapshot and the new live generation. Nothing is removed after a
    // partial or changed scan. This is for a trusted, cooperating directory.
    pub(super) fn trim_snapshots(
        &self,
        managed: ManagedSnapshot,
        current: &Path,
        limits: Limits,
    ) -> io::Result<()> {
        let dir = self.backup_dir();
        let version = directory_stamp(&dir)?;
        let candidates = scan(&dir, managed.owner, &self.key, limits)?;
        if !candidates.iter().any(|candidate| candidate.path == current) {
            return Err(invalid());
        }
        let excess = candidates.len().saturating_sub(KEEP);
        if excess == 0 {
            return Ok(());
        }
        if self.snapshot_owner().map_err(io::Error::other)? != managed.owner
            || scan(&dir, managed.owner, &self.key, limits)? != candidates
            || directory_stamp(&dir)? != version
        {
            return Err(invalid());
        }
        self.verified_disk_generation().map_err(io::Error::other)?;

        // Keep the freshly created generation even if the system clock moved.
        for candidate in candidates.iter().filter(|c| c.path != current).take(excess) {
            if file_stamp(&fs::symlink_metadata(&candidate.path)?)? != candidate.stamp {
                return Err(invalid());
            }
            fs::remove_file(&candidate.path)?;
        }
        Ok(())
    }
}
