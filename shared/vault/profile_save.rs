use super::super::{
    check_generation, create_private_at, open_at, owned_directory, private_directory, private_file,
    same_inode,
};
use super::{profile_at, ProtectedProfileLease};
use crate::vault::{
    authenticate_payload,
    file::{authenticate_password, read_envelope, write_envelope, Envelope, MAX_ENVELOPE_LEN},
    random, seal, Header, Key, Result, INVALID, LIMIT, MAGIC,
};
use sha2::{Digest, Sha256};
use std::{
    ffi::{CStr, CString},
    fs::{File, Metadata},
    io::{self, Seek},
    os::fd::AsRawFd,
    sync::Arc,
};
use zeroize::Zeroizing;

#[path = "profile_factors.rs"]
mod factors;

#[path = "profile_history.rs"]
mod snapshots;
pub use snapshots::{AutomaticSnapshot, ProtectedSnapshotOutcome};

const PRIMARY: &CStr = c"settings.slvault";
const PENDING: &CStr = c".settings-save-pending";
const REOPEN: &str =
    "Protected settings save was not confirmed. Reopen the vault before continuing.";

#[derive(PartialEq, Eq)]
struct Proof {
    header: [u8; 32],
    tag: [u8; 16],
    body: [u8; 32],
}

impl Proof {
    fn of(envelope: &Envelope) -> Result<Self> {
        Self::new(&envelope.header, envelope.tag, &envelope.body)
    }

    fn new(header: &Header, tag: [u8; 16], body: &[u8]) -> Result<Self> {
        let header = serde_json::to_vec(header).map_err(|_| REOPEN)?;
        Ok(Self {
            header: Sha256::digest(&header).into(),
            tag,
            body: Sha256::digest(body).into(),
        })
    }
}

/// Authenticated write capability for one protected generation. Owns the
/// root and profile leases and the zeroizing data key, not the password.
pub struct ProtectedProfileSession {
    scope: ProtectedProfileLease,
    incarnation: Arc<()>,
    key: Key,
    header: Header,
    generation: Metadata,
    proof: Proof,
    last_snapshot: Option<std::time::Instant>,
}

/// Equality means the same authenticated revision of the same live session.
/// An observation alone grants no permission to read or write protected data.
pub struct ProtectedRevision {
    incarnation: Arc<()>,
    header: [u8; 32],
}

impl ProtectedRevision {
    pub fn matches(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.incarnation, &other.incarnation) && self.header == other.header
    }
}

/// One authenticated encrypted input bound to the selected descriptor.
/// Managed inputs are also pinned to their original profile, directory and
/// component. No ambient path or credential provider is consulted.
pub struct ProtectedRestoreSource {
    file: File,
    generation: Metadata,
    proof: Proof,
    payload: Zeroizing<Vec<u8>>,
    managed_name: Option<snapshots::ManagedRestoreName>,
}

impl ProtectedRestoreSource {
    /// Only snapshots authenticated by the owning active session have this
    /// provenance; a password-authenticated external file never has it.
    pub fn is_managed_snapshot(&self) -> bool {
        self.managed_name.is_some()
    }

    pub fn open_selected(path: &std::path::Path) -> Result<File> {
        let file = crate::vault::file::input_file(path)?;
        private_file(&file).map_err(|_| "Select a private, single-link backup file (mode 0600).")?;
        Ok(file)
    }

    pub fn authenticate(mut file: File, password: &str) -> Result<Self> {
        // SAFETY: F_GETFL only inspects a live, borrowed descriptor.
        let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFL) };
        if flags < 0 || flags & libc::O_ACCMODE != libc::O_RDONLY {
            return Err(INVALID.into());
        }
        let generation = private_file(&file).map_err(|_| INVALID)?;
        if generation.len() == 0 || generation.len() > MAX_ENVELOPE_LEN {
            return Err(INVALID.into());
        }
        file.rewind().map_err(|_| INVALID)?;
        let (envelope, _, payload) = authenticate_password(&file, password)?;
        check_generation(&generation, &file).map_err(|_| INVALID)?;
        Ok(Self {
            file,
            generation,
            proof: Proof::of(&envelope)?,
            payload,
            managed_name: None,
        })
    }

    pub fn recheck(&self) -> Result<&[u8]> {
        let changed = "The selected encrypted backup changed. Review it again.";
        let check = || {
            check_generation(&self.generation, &self.file).map_err(|_| changed)?;
            if let Some(name) = &self.managed_name {
                name.check(&self.generation).map_err(|_| changed)?;
            }
            Ok::<_, &str>(())
        };
        check()?;
        let mut file = &self.file;
        file.rewind().map_err(|_| changed)?;
        let envelope = read_envelope(file).map_err(|_| changed)?;
        if Proof::of(&envelope)? != self.proof {
            return Err(changed.into());
        }
        check()?;
        Ok(&self.payload)
    }

    fn recheck_in_vault(&self, directory: &File) -> Result<()> {
        if let Some(name) = &self.managed_name {
            name.require_vault(directory)?;
        }
        self.recheck().map(|_| ())
    }
}

/// A verified encrypted copy created under the held vault directory. The
/// component is informational, not a pathname authorization or write handle.
pub struct ProtectedRollback {
    component: CString,
    file: File,
    proof: Proof,
    source_generation: Metadata,
}

impl ProtectedRollback {
    pub fn file_name(&self) -> &CStr {
        &self.component
    }
}

struct Staged {
    directory: File,
    file: File,
    header: Header,
    proof: Proof,
}

impl ProtectedProfileLease {
    /// Authenticate and bind the exact starting encrypted generation. The
    /// caller must validate the returned DTO before using the session.
    pub fn unlock(self, password: &str) -> Result<(ProtectedProfileSession, Zeroizing<Vec<u8>>)> {
        self.authenticate(|file| authenticate_password(file, password))
    }

    fn authenticate(
        self,
        read: impl FnOnce(&File) -> Result<(Envelope, Key, Zeroizing<Vec<u8>>)>,
    ) -> Result<(ProtectedProfileSession, Zeroizing<Vec<u8>>)> {
        owned_directory(&self.root).map_err(|_| INVALID)?;
        let current = profile_at(&self.root).map_err(|_| INVALID)?;
        let (encrypted, key, bytes, generation) = self.active.read_checked(&current, |file| {
            let (encrypted, key, bytes) = read(file)?;
            let generation = private_file(file).map_err(|_| INVALID)?;
            Ok((encrypted, key, bytes, generation))
        })?;
        let proof = Proof::of(&encrypted)?;
        Ok((
            ProtectedProfileSession {
                scope: self,
                incarnation: Arc::new(()),
                key,
                header: encrypted.header,
                generation,
                proof,
                last_snapshot: None,
            },
            bytes,
        ))
    }
}

impl ProtectedProfileSession {
    /// Save an already schema-validated payload. On any error this trusted
    /// session is consumed: the caller must freshly reopen and authenticate.
    /// This does not create history, use a pathname fallback, or exclude
    /// processes that do not participate in the held advisory leases.
    pub fn save(self, data: &[u8]) -> Result<Self> {
        let staged = self.stage(data)?;
        self.publish(staged, |_| Ok(()))
    }

    /// Return only the acknowledged generation for a user-requested encrypted
    /// export. The caller never receives a data key, path or unlock factor.
    pub fn backup_payload(&self) -> Result<Zeroizing<Vec<u8>>> {
        let current = self.current_envelope()?;
        authenticate_payload(&current.header, &current.tag, &current.body, &self.key)
    }

    /// Preserve the current generation by descriptor after authenticated
    /// confirmation. Existing names are never opened for writing. Failure
    /// never changes settings, and uncertain copies are never erased here.
    pub fn prepare_restore_rollback(
        &self,
        source: &ProtectedRestoreSource,
        id: [u8; 16],
    ) -> Result<ProtectedRollback> {
        let directory = self.vault_directory()?;
        source.recheck_in_vault(&directory)?;
        let current = self.current_envelope()?;
        if same_inode(&self.generation, &source.generation).is_ok() {
            return Err("Select a separate encrypted backup, not the active settings.".into());
        }
        if !matches!(open_at(&directory, PENDING, libc::O_PATH), Err(error) if error.kind() == io::ErrorKind::NotFound)
        {
            return Err(REOPEN.into());
        }
        let component = CString::new(format!(
            "pre-restore-{}.slvault",
            base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, id),
        ))
        .map_err(|_| REOPEN)?;
        let mut file = create_private_at(&directory, &component)
            .map_err(|_| "Could not reserve a new encrypted rollback file.")?;
        let tag = write_envelope(&mut file, &current.header, &current.body, &self.key)?;
        if tag != current.tag {
            return Err(REOPEN.into());
        }
        file.sync_all()
            .and_then(|()| directory.sync_all())
            .map_err(|_| REOPEN)?;
        let copied = read_named(&directory, &component, &file, &self.proof)?;
        authenticate_payload(&copied.header, &copied.tag, &copied.body, &self.key)?;
        Ok(ProtectedRollback {
            component,
            file,
            proof: Proof::of(&copied)?,
            source_generation: source.generation.clone(),
        })
    }

    /// Use the original descriptor writer, but require a verified independent
    /// rollback for this exact starting generation and the held source.
    pub fn restore_with_rollback(
        self,
        data: &[u8],
        source: &ProtectedRestoreSource,
        rollback: &ProtectedRollback,
    ) -> Result<Self> {
        let verify = |directory: &File| -> Result<()> {
            source.recheck_in_vault(directory)?;
            check_generation(&rollback.source_generation, &source.file).map_err(|_| REOPEN)?;
            if rollback.proof != self.proof {
                return Err(REOPEN.into());
            }
            read_named(directory, &rollback.component, &rollback.file, &self.proof)?;
            Ok(())
        };
        verify(&self.scope.active.layout.vault)?;
        let staged = self.stage(data)?;
        self.publish(staged, |directory| {
            // The checked rollback proof is tied to the old generation.
            source.recheck_in_vault(directory)?;
            read_named(
                directory,
                &rollback.component,
                &rollback.file,
                &rollback.proof,
            )?;
            Ok(())
        })
    }

    fn publish(self, staged: Staged, verify: impl FnOnce(&File) -> Result<()>) -> Result<Self> {
        // A stale or substituted stage is also not authority to exchange.
        read_named(&staged.directory, PENDING, &staged.file, &staged.proof)?;
        verify(&staged.directory)?;
        self.verify_current()?;
        exchange(&staged.directory).map_err(|_| REOPEN)?;
        self.acknowledge(staged)
    }

    fn current_envelope(&self) -> Result<Envelope> {
        owned_directory(&self.scope.root).map_err(|_| REOPEN)?;
        let current = profile_at(&self.scope.root).map_err(|_| REOPEN)?;
        self.scope.active.recheck(&current).map_err(|_| REOPEN)?;
        let file = open_at(
            &self.scope.active.layout.vault,
            PRIMARY,
            libc::O_RDONLY | libc::O_NONBLOCK,
        )
        .map_err(|_| REOPEN)?;
        check_generation(&self.generation, &file).map_err(|_| REOPEN)?;
        let envelope = read_envelope(&file).map_err(|_| REOPEN)?;
        if Proof::of(&envelope)? != self.proof {
            return Err(REOPEN.into());
        }
        check_generation(&self.generation, &file).map_err(|_| REOPEN)?;
        self.scope
            .active
            .recheck(&profile_at(&self.scope.root).map_err(|_| REOPEN)?)
            .map_err(|_| REOPEN)?;
        Ok(envelope)
    }

    /// Resolve the current selection, not merely the original root inode.
    /// No close or key ceremony can begin over an unacknowledged write.
    fn selected_root(&self, home: &std::path::Path) -> Result<super::super::ConfigRoot> {
        use super::super::{ConfigRoot, ConfigRootResolution};
        let ConfigRootResolution::Resolved(root) =
            ConfigRoot::resolve(Some(home.as_os_str()), None).map_err(|_| REOPEN)?
        else {
            return Err(REOPEN.into());
        };
        let current = root.current().and_then(|current| owned_directory(&current)).map_err(|_| REOPEN)?;
        let held = owned_directory(&self.scope.root).map_err(|_| REOPEN)?;
        same_inode(&current, &held).map_err(|_| REOPEN)?;
        let vault = self.vault_directory()?;
        if !matches!(open_at(&vault, PENDING, libc::O_PATH), Err(error) if error.kind() == io::ErrorKind::NotFound) {
            return Err(REOPEN.into());
        }
        Ok(root)
    }

    /// This does not make untrusted paths or non-cooperating writers safe.
    pub fn confirms_saved_settings(&self, home: &std::path::Path, expected: &[u8]) -> Result<()> {
        let root = self.selected_root(home)?;
        if self.backup_payload()?.as_slice() != expected {
            return Err(REOPEN.into());
        }
        root.recheck().map_err(|_| REOPEN.into())
    }

    pub fn selected_revision(&self, home: &std::path::Path) -> Result<ProtectedRevision> {
        let root = self.selected_root(home)?;
        self.verify_current()?;
        root.recheck().map_err(|_| REOPEN)?;
        Ok(ProtectedRevision {
            incarnation: self.incarnation.clone(),
            header: self.proof.header,
        })
    }

    fn verify_current(&self) -> Result<()> {
        self.current_envelope().map(drop)
    }

    fn vault_directory(&self) -> Result<File> {
        let vault = &self.scope.active.layout.vault;
        let directory =
            open_at(vault, c".", libc::O_RDONLY | libc::O_DIRECTORY).map_err(|_| REOPEN)?;
        same_inode(
            &private_directory(vault).map_err(|_| REOPEN)?,
            &private_directory(&directory).map_err(|_| REOPEN)?,
        )
        .map_err(|_| REOPEN)?;
        Ok(directory)
    }

    fn stage(&self, data: &[u8]) -> Result<Staged> {
        if data.len() > LIMIT {
            return Err("Vault data exceeds 64 MiB.".into());
        }
        let mut header = self.header.clone();
        header.body_nonce = random()?;
        let body = seal(&self.key, header.body_nonce, MAGIC, data)?;
        self.stage_envelope(header, body, |fresh| {
            let bytes = authenticate_payload(&fresh.header, &fresh.tag, &fresh.body, &self.key)?;
            if bytes.as_slice() != data {
                return Err(REOPEN.into());
            }
            Ok(())
        })
    }

    fn stage_envelope(
        &self,
        mut header: Header,
        body: Vec<u8>,
        authenticate: impl FnOnce(&Envelope) -> Result<()>,
    ) -> Result<Staged> {
        self.verify_current()?;
        let directory = self.vault_directory()?;
        header.header_nonce = random()?;
        header.managed_v1 = None;
        // One fixed, no-clobber slot: existing evidence means reconcile by
        // explicit recovery, never create more stages or erase it automatically.
        let mut file = create_private_at(&directory, PENDING).map_err(|_| REOPEN)?;
        let tag = write_envelope(&mut file, &header, &body, &self.key)?;
        file.sync_all()
            .and_then(|()| directory.sync_all())
            .map_err(|_| REOPEN)?;

        let proof = Proof::new(&header, tag, &body)?;
        drop(body);
        let fresh = read_named(&directory, PENDING, &file, &proof)?;
        authenticate(&fresh)?;
        Ok(Staged {
            directory,
            file,
            header,
            proof,
        })
    }

    fn acknowledge(mut self, staged: Staged) -> Result<Self> {
        owned_directory(&self.scope.root).map_err(|_| REOPEN)?;
        let active = &mut self.scope.active;
        let current = profile_at(&self.scope.root).map_err(|_| REOPEN)?;
        let live = active.checked_layout(&current).map_err(|_| REOPEN)?;
        // Exchange legitimately changes the attributes of both inodes. The
        // pinned descriptors and exact authenticated evidence, not their old
        // ctime, decide whether these are the two intended generations.
        let acknowledged = private_file(&staged.file).map_err(|_| REOPEN)?;
        check_generation(&acknowledged, &live.data).map_err(|_| REOPEN)?;
        let fresh = read_named(&staged.directory, PRIMARY, &staged.file, &staged.proof)?;
        authenticate_payload(&fresh.header, &fresh.tag, &fresh.body, &self.key)
            .map_err(|_| REOPEN)?;
        drop(fresh);
        let displaced_version = private_file(&active.layout.data).map_err(|_| REOPEN)?;
        read_named(&staged.directory, PENDING, &active.layout.data, &self.proof)?;
        staged.directory.sync_all().map_err(|_| REOPEN)?;

        // Remove only the already-verified displaced ciphertext. An earlier
        // failure preserves both names; there is no rollback or automatic repair.
        let displaced = open_at(&staged.directory, PENDING, libc::O_PATH).map_err(|_| REOPEN)?;
        check_generation(&displaced_version, &displaced).map_err(|_| REOPEN)?;
        // SAFETY: descriptor is live and the fixed C string names a regular file.
        if unsafe { libc::unlinkat(staged.directory.as_raw_fd(), PENDING.as_ptr(), 0) } != 0 {
            return Err(REOPEN.into());
        }
        staged.directory.sync_all().map_err(|_| REOPEN)?;

        let observed = active
            .checked_layout(&profile_at(&self.scope.root).map_err(|_| REOPEN)?)
            .map_err(|_| REOPEN)?;
        check_generation(&acknowledged, &observed.data).map_err(|_| REOPEN)?;
        read_named(&staged.directory, PRIMARY, &staged.file, &staged.proof)?;
        // Only the exact acknowledged inode is installed into the original lease.
        active.layout.data = observed.data;
        self.generation = acknowledged;
        self.header = staged.header;
        self.proof = staged.proof;
        Ok(self)
    }
}

fn read_named(directory: &File, name: &CStr, anchor: &File, proof: &Proof) -> Result<Envelope> {
    let version = private_file(anchor).map_err(|_| REOPEN)?;
    if version.len() == 0 || version.len() > MAX_ENVELOPE_LEN {
        return Err(REOPEN.into());
    }
    let read = open_at(directory, name, libc::O_RDONLY | libc::O_NONBLOCK).map_err(|_| REOPEN)?;
    check_generation(&version, &read).map_err(|_| REOPEN)?;
    let envelope = read_envelope(&read).map_err(|_| REOPEN)?;
    if Proof::of(&envelope)? != *proof {
        return Err(REOPEN.into());
    }
    check_generation(&version, &read).map_err(|_| REOPEN)?;
    check_generation(&version, anchor).map_err(|_| REOPEN)?;
    let named = open_at(directory, name, libc::O_PATH).map_err(|_| REOPEN)?;
    check_generation(&version, &named).map_err(|_| REOPEN)?;
    Ok(envelope)
}

fn exchange(directory: &File) -> io::Result<()> {
    // SAFETY: both names are live NUL-terminated components and both
    // directory arguments reference the same live directory descriptor.
    let fd = directory.as_raw_fd();
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            fd,
            PENDING.as_ptr(),
            fd,
            PRIMARY.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    if result != 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
#[path = "profile_save_fixture.rs"]
mod tests;
