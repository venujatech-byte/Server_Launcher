//! Descriptor-owned automatic snapshots and bounded retention.
use super::*;
use crate::vault::{
    history::{scan::Limits, EVERY},
    ManagedSnapshot,
};
use std::{os::unix::fs::MetadataExt, time::Instant};

#[path = "profile_history_rotation.rs"]
mod rotation;
use rotation::Published;

const HISTORY: &CStr = c"automatic-backups";
const STAGE: &CStr = c".automatic-snapshot-pending";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProtectedSnapshotOutcome {
    NotDue,
    Written,
    WrittenRotationIncomplete,
    Unconfirmed,
}

impl ProtectedProfileSession {
    /// Return the acknowledged settings capability even if automatic history
    /// subsequently fails. An unconfirmed primary never creates history.
    pub fn save_with_snapshot(self, data: &[u8]) -> Result<(Self, ProtectedSnapshotOutcome)> {
        use ProtectedSnapshotOutcome::*;
        if self.last_snapshot.is_some_and(|at| at.elapsed() < EVERY) {
            return self.save(data).map(|saved| (saved, NotDue));
        }
        let previous = self.current_envelope()?;
        let mut saved = self.save(data)?;
        let outcome = match saved.write_snapshot(previous) {
            Ok(published) => {
                saved.last_snapshot = Some(Instant::now());
                if saved.trim_history(&published, Limits::DEFAULT).is_ok() {
                    Written
                } else {
                    WrittenRotationIncomplete
                }
            }
            Err(_) => Unconfirmed,
        };
        Ok((saved, outcome))
    }

    fn write_snapshot(&self, mut previous: Envelope) -> Result<Published> {
        if previous.header.managed_v1.is_some() {
            return Err(REOPEN.into());
        }
        authenticate_payload(&previous.header, &previous.tag, &previous.body, &self.key)?;
        self.verify_current()?;
        let vault = self.vault_directory()?;
        let meta = private_directory(&vault).map_err(|_| REOPEN)?;
        let mut scope = Sha256::new();
        scope.update(b"SLV1:managed-v1:linux-vault-directory\0");
        scope.update(meta.dev().to_le_bytes());
        scope.update(meta.ino().to_le_bytes());
        let managed = ManagedSnapshot {
            // Namespace hint only. Authentication with this active lineage's
            // data key, not an inode or filename, proves ownership.
            owner: scope.finalize()[..16].try_into().expect("128-bit owner"),
            id: random()?,
        };
        let component = CString::new(managed.filename()).map_err(|_| REOPEN)?;
        let directory = open_history(&vault)?;
        let version = private_directory(&directory).map_err(|_| REOPEN)?;
        let mut file = create_private_at(&directory, STAGE).map_err(|_| REOPEN)?;
        directory.sync_all().map_err(|_| REOPEN)?;
        previous.header.managed_v1 = Some(managed);
        previous.header.header_nonce = random()?;
        let tag = write_envelope(&mut file, &previous.header, &previous.body, &self.key)?;
        let proof = Proof::new(&previous.header, tag, &previous.body)?;
        drop(previous);
        file.sync_all().map_err(|_| REOPEN)?;
        let copied = read_named(&directory, STAGE, &file, &proof)?;
        authenticate_payload(&copied.header, &copied.tag, &copied.body, &self.key)?;
        drop(copied);
        self.verify_current()?;
        check_history(&vault, &version)?;
        let fd = directory.as_raw_fd();
        // SAFETY: live descriptor and NUL-terminated names. A collision
        // cannot replace an older encrypted copy.
        if unsafe {
            libc::syscall(
                libc::SYS_renameat2,
                fd,
                STAGE.as_ptr(),
                fd,
                component.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        } != 0
        {
            return Err(REOPEN.into());
        }
        directory.sync_all().map_err(|_| REOPEN)?;
        check_history(&vault, &version)?;
        read_named(&directory, &component, &file, &proof)?;
        Ok(Published {
            vault,
            directory,
            file,
            version,
            component,
            managed,
            proof,
        })
    }
}

fn read_history(vault: &File) -> io::Result<File> {
    let directory = open_at(vault, HISTORY, libc::O_RDONLY | libc::O_DIRECTORY)?;
    private_directory(&directory)?;
    Ok(directory)
}

fn open_history(vault: &File) -> Result<File> {
    match read_history(vault) {
        Ok(directory) => Ok(directory),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // SAFETY: fixed name under a live private descriptor. No replacement.
            if unsafe { libc::mkdirat(vault.as_raw_fd(), HISTORY.as_ptr(), 0o700) } != 0 {
                return Err(REOPEN.into());
            }
            let directory = read_history(vault).map_err(|_| REOPEN)?;
            vault.sync_all().map_err(|_| REOPEN)?;
            Ok(directory)
        }
        Err(_) => Err(REOPEN.into()),
    }
}

fn check_history(vault: &File, version: &Metadata) -> Result<()> {
    let current = read_history(vault).map_err(|_| REOPEN)?;
    same_inode(version, &private_directory(&current).map_err(|_| REOPEN)?)
        .map_err(|_| REOPEN.into())
}
