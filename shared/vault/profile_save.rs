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
    ffi::CStr,
    fs::{File, Metadata},
    io,
    os::fd::AsRawFd,
};
use zeroize::Zeroizing;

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
    key: Key,
    header: Header,
    generation: Metadata,
    proof: Proof,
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
        owned_directory(&self.root).map_err(|_| INVALID)?;
        let current = profile_at(&self.root).map_err(|_| INVALID)?;
        let (encrypted, key, bytes, generation) = self.active.read_checked(&current, |file| {
            let (encrypted, key, bytes) = authenticate_password(file, password)?;
            let generation = private_file(file).map_err(|_| INVALID)?;
            Ok((encrypted, key, bytes, generation))
        })?;
        let proof = Proof::of(&encrypted)?;
        Ok((
            ProtectedProfileSession {
                scope: self,
                key,
                header: encrypted.header,
                generation,
                proof,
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
        // A stale or substituted stage is also not authority to exchange.
        read_named(&staged.directory, PENDING, &staged.file, &staged.proof)?;
        self.verify_current()?;
        exchange(&staged.directory).map_err(|_| REOPEN)?;
        self.acknowledge(staged)
    }

    fn verify_current(&self) -> Result<()> {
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
        Ok(())
    }

    fn stage(&self, data: &[u8]) -> Result<Staged> {
        if data.len() > LIMIT {
            return Err("Vault data exceeds 64 MiB.".into());
        }
        self.verify_current()?;
        let vault = &self.scope.active.layout.vault;
        let directory =
            open_at(vault, c".", libc::O_RDONLY | libc::O_DIRECTORY).map_err(|_| REOPEN)?;
        same_inode(
            &private_directory(vault).map_err(|_| REOPEN)?,
            &private_directory(&directory).map_err(|_| REOPEN)?,
        )
        .map_err(|_| REOPEN)?;
        let mut header = self.header.clone();
        header.header_nonce = random()?;
        header.body_nonce = random()?;
        header.managed_v1 = None;
        let body = seal(&self.key, header.body_nonce, MAGIC, data)?;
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
        if authenticate_payload(&fresh.header, &fresh.tag, &fresh.body, &self.key)?.as_slice()
            != data
        {
            return Err(REOPEN.into());
        }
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
