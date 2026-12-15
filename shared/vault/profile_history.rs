//! Descriptor-owned automatic snapshots and bounded retention.
use super::*;
use crate::vault::{
    history::{
        scan::{file_stamp, managed_id, Limits},
        EVERY,
    },
    ManagedSnapshot,
};
use std::{
    ffi::OsStr,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    time::Instant,
};

#[path = "profile_history_rotation.rs"]
mod rotation;
pub use rotation::AutomaticSnapshot;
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

/// An already authenticated managed source keeps the original directory
/// descriptors alive. Rechecks require that its canonical name still resolves
/// to exactly the authenticated inode and generation under those descriptors.
pub(super) struct ManagedRestoreName {
    vault: File,
    directory: File,
    component: CString,
}

impl ManagedRestoreName {
    pub(super) fn check(&self, generation: &Metadata) -> Result<()> {
        let directory = private_directory(&self.directory).map_err(|_| REOPEN)?;
        check_history(&self.vault, &directory)?;
        check_no_snapshot_stage(&self.directory)?;
        let file = open_at(&self.directory, &self.component, libc::O_PATH).map_err(|_| REOPEN)?;
        check_generation(generation, &file).map_err(|_| REOPEN.into())
    }

    pub(super) fn require_vault(&self, directory: &File) -> Result<()> {
        same_inode(
            &private_directory(&self.vault).map_err(|_| REOPEN)?,
            &private_directory(directory).map_err(|_| REOPEN)?,
        )
        .map_err(|_| REOPEN.into())
    }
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

    /// Authenticate an explicit managed component using the current session's
    /// data key, not an older password. The returned capability can only be
    /// restored into this vault and must be rechecked at confirmation.
    pub fn authenticate_automatic_snapshot(&self, name: &OsStr) -> Result<ProtectedRestoreSource> {
        let unavailable = "Selected automatic backup is unavailable or failed verification.";
        self.verify_current()?;
        let vault = self.vault_directory()?;
        let owner = history_owner(&vault)?;
        let id = managed_id(name, &ManagedSnapshot::prefix(&owner)).ok_or(unavailable)?;
        let component = CString::new(name.as_bytes()).map_err(|_| unavailable)?;
        let directory = read_history(&vault).map_err(|_| unavailable)?;
        check_no_snapshot_stage(&directory).map_err(|_| unavailable)?;

        let mut remaining = MAX_ENVELOPE_LEN;
        let (file, envelope, stamp) = rotation::read_candidate(&directory, &component, &mut remaining)
            .map_err(|_| unavailable)?;
        if envelope.header.managed_v1 != Some(ManagedSnapshot { owner, id }) {
            return Err(unavailable.into());
        }
        let generation = private_file(&file).map_err(|_| unavailable)?;
        if file_stamp(&generation).map_err(|_| unavailable)? != stamp {
            return Err(unavailable.into());
        }
        let proof = Proof::of(&envelope)?;
        let payload = authenticate_payload(&envelope.header, &envelope.tag, &envelope.body, &self.key)
            .map_err(|_| unavailable)?;
        let managed_name = ManagedRestoreName { vault, directory, component };
        self.verify_current()?;
        managed_name.check(&generation).map_err(|_| unavailable)?;
        check_generation(&generation, &file).map_err(|_| unavailable)?;
        Ok(ProtectedRestoreSource {
            file,
            generation,
            proof,
            payload,
            managed_name: Some(managed_name),
        })
    }

    fn write_snapshot(&self, mut previous: Envelope) -> Result<Published> {
        if previous.header.managed_v1.is_some() {
            return Err(REOPEN.into());
        }
        authenticate_payload(&previous.header, &previous.tag, &previous.body, &self.key)?;
        self.verify_current()?;
        let vault = self.vault_directory()?;
        let managed = ManagedSnapshot {
            owner: history_owner(&vault)?,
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

fn history_owner(vault: &File) -> Result<[u8; 16]> {
    let meta = private_directory(vault).map_err(|_| REOPEN)?;
    let mut scope = Sha256::new();
    scope.update(b"SLV1:managed-v1:linux-vault-directory\0");
    scope.update(meta.dev().to_le_bytes());
    scope.update(meta.ino().to_le_bytes());
    // Namespace hint only: authenticated ownership comes from the data key.
    scope.finalize()[..16].try_into().map_err(|_| REOPEN.into())
}

fn check_no_snapshot_stage(directory: &File) -> Result<()> {
    match open_at(directory, STAGE, libc::O_PATH) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        _ => Err(REOPEN.into()),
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
