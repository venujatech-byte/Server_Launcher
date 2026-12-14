//! Portable vault format; no ambient keys and no implicit legacy fallback.
//! The immutable body and mutable header have separate AEAD tags so changing
//! a key slot never requires re-encrypting the payload.
use crate::credential_store::{self, Scope};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chacha20poly1305::{
    aead::{Aead, Payload},
    KeyInit, XChaCha20Poly1305,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

type Key = Zeroizing<[u8; 32]>;
type Nonce = [u8; 24];
type Result<T> = std::result::Result<T, String>;
const MAGIC: &[u8; 4] = b"SLV1";
const PRIMARY: &[u8] = b"SLV1:primary";
const LIMIT: usize = 64 * 1024 * 1024;
const INVALID: &str = "Could not unlock this vault.";
const KDF: [u32; 3] = [65_536, 3, 4]; // RFC 9106 §4, second recommended profile

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Slot {
    nonce: Nonce,
    wrapped: Vec<u8>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Mode {
    Password { argon2id: [u32; 3], salt: [u8; 16] },
    Os { reference: String },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    key_mode: Mode,
    primary: Slot,
    recovery: Option<Slot>,
    body_nonce: Nonce,
    header_nonce: Nonce,
}

pub struct Vault {
    path: PathBuf,
    header: Header,
    tag: [u8; 16],
    body: Vec<u8>,
}

pub struct UnlockedVault {
    vault: Vault,
    key: Key,
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut value = [0; N];
    getrandom::fill(&mut value).map_err(|_| "Secure randomness unavailable.")?;
    Ok(value)
}

fn seal(key: &Key, nonce: Nonce, aad: &[u8], msg: &[u8]) -> Result<Vec<u8>> {
    XChaCha20Poly1305::new((&**key).into())
        .encrypt(&nonce.into(), Payload { aad, msg })
        .map_err(|_| INVALID.into())
}

fn unseal(key: &Key, nonce: Nonce, aad: &[u8], msg: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    XChaCha20Poly1305::new((&**key).into())
        .decrypt(&nonce.into(), Payload { aad, msg })
        .map(Zeroizing::new)
        .map_err(|_| INVALID.into())
}

fn derive(mode: &Mode, password: &str) -> Result<Key> {
    let Mode::Password { argon2id, salt } = mode else { return Err(INVALID.into()); };
    // Do not allocate memory or accept weaker work factors based on untrusted metadata.
    if *argon2id != KDF || password.is_empty() {
        return Err(INVALID.into());
    }
    let mut key = Zeroizing::new([0; 32]);
    let params = Params::new(KDF[0], KDF[1], KDF[2], Some(32)).map_err(|_| INVALID)?;
    // Own the workspace so it is wiped even if derivation returns early.
    let mut memory = Zeroizing::new(Vec::new());
    memory
        .try_reserve_exact(params.block_count())
        .map_err(|_| INVALID)?;
    memory.resize_with(params.block_count(), argon2::Block::new);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into_with_memory(password.as_bytes(), salt, &mut key[..], &mut memory[..])
        .map_err(|_| INVALID)?;
    Ok(key)
}

fn os_key(reference: &str) -> Result<Key> {
    let raw = credential_store::fetch(reference, Scope::Vault)
        .map_err(|_| "OS vault key unavailable. Unlock the credential store or use recovery.")?;
    Ok(Zeroizing::new(raw[..].try_into().map_err(|_| INVALID)?))
}

fn wrap(key: &Key, kek: &Key, label: &[u8]) -> Result<Slot> {
    let nonce = random()?;
    Ok(Slot {
        nonce,
        wrapped: seal(kek, nonce, label, &key[..])?,
    })
}

fn primary(key: &Key, password: &str) -> Result<(Mode, Slot)> {
    let mode = Mode::Password {
        argon2id: KDF,
        salt: random()?,
    };
    let slot = wrap(key, &derive(&mode, password)?, PRIMARY)?;
    Ok((mode, slot))
}

fn parent(path: &Path) -> &Path {
    path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

fn input_file(path: &Path) -> Result<fs::File> {
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return Err("Select a regular backup file, not a link.".into());
    }
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options
        .read(true)
        .open(path)
        .map_err(|_| "Could not open the backup.")?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(INVALID.into());
    }
    Ok(file)
}

pub fn read_legacy(path: &Path) -> Result<Zeroizing<Vec<u8>>> {
    let mut data = Zeroizing::new(Vec::new());
    input_file(path)?
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut data)
        .map_err(|_| "Could not read the backup.")?;
    if data.len() > LIMIT {
        return Err("Backup exceeds 64 MiB.".into());
    }
    Ok(data)
}

impl Vault {
    pub fn create(path: &Path, password: &str, data: &[u8]) -> Result<UnlockedVault> {
        if data.len() > LIMIT {
            return Err("Vault data exceeds 64 MiB.".into());
        }
        let key = Zeroizing::new(random()?);
        let (key_mode, primary) = primary(&key, password)?;
        let header = Header {
            key_mode,
            primary,
            recovery: None,
            body_nonce: random()?,
            header_nonce: random()?,
        };
        let body = seal(&key, header.body_nonce, MAGIC, data)?;
        let mut vault = Self {
            path: path.into(),
            header,
            tag: [0; 16],
            body,
        };
        vault.persist(&key, false)?;
        Ok(UnlockedVault { vault, key })
    }

    pub fn open(path: &Path) -> Result<Self> {
        let mut file = input_file(path)?;
        let mut prefix = [0; 8];
        file.read_exact(&mut prefix).map_err(|_| INVALID)?;
        let n = u32::from_be_bytes(prefix[4..].try_into().map_err(|_| INVALID)?) as usize;
        if &prefix[..4] != MAGIC || n > 8192 {
            return Err(INVALID.into());
        }
        let mut encoded = vec![0; n];
        file.read_exact(&mut encoded).map_err(|_| INVALID)?;
        let header: Header = serde_json::from_slice(&encoded).map_err(|_| INVALID)?;
        if serde_json::to_vec(&header).map_err(|_| INVALID)? != encoded {
            return Err(INVALID.into());
        }
        let mut tag = [0; 16];
        file.read_exact(&mut tag).map_err(|_| INVALID)?;
        let mut body = Vec::new();
        file.take((LIMIT + 17) as u64)
            .read_to_end(&mut body)
            .map_err(|_| INVALID)?;
        if !(16..=LIMIT + 16).contains(&body.len()) {
            return Err(INVALID.into());
        }
        Ok(Self {
            path: path.into(),
            header,
            tag,
            body,
        })
    }

    fn verify(&self, key: &Key) -> Result<Zeroizing<Vec<u8>>> {
        let bytes = serde_json::to_vec(&self.header).map_err(|_| INVALID)?;
        unseal(key, self.header.header_nonce, &bytes, &self.tag)?;
        unseal(key, self.header.body_nonce, MAGIC, &self.body)
    }

    fn open_slot(self, kek: &Key, recovery: bool) -> Result<UnlockedVault> {
        let (slot, label) = if recovery {
            (
                self.header.recovery.as_ref().ok_or(INVALID)?,
                b"SLV1:recovery".as_slice(),
            )
        } else {
            (&self.header.primary, PRIMARY)
        };
        let raw = unseal(kek, slot.nonce, label, &slot.wrapped)?;
        let key = Zeroizing::new(raw[..].try_into().map_err(|_| INVALID)?);
        self.verify(&key)?;
        Ok(UnlockedVault { vault: self, key })
    }

    pub fn unlock(self, password: &str) -> Result<UnlockedVault> {
        let kek = derive(&self.header.key_mode, password)?;
        self.open_slot(&kek, false)
    }

    /// For a trusted local vault only. Never call this on an imported backup:
    /// the reference is not authenticated until after we consult the OS.
    pub fn unlock_os(self) -> Result<UnlockedVault> {
        let Mode::Os { reference } = &self.header.key_mode else { return Err(INVALID.into()); };
        let kek = os_key(reference)?;
        self.open_slot(&kek, false)
    }

    pub fn recover(self, recovery: &str) -> Result<UnlockedVault> {
        let mut key = Zeroizing::new([0; 32]);
        if URL_SAFE_NO_PAD
            .decode_slice(recovery.trim(), &mut key[..])
            .map_err(|_| INVALID)?
            != 32
        {
            return Err(INVALID.into());
        }
        self.open_slot(&key, true)
    }

    fn persist(&mut self, key: &Key, overwrite: bool) -> Result<()> {
        let parent = parent(&self.path);
        let mut dir = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dir.mode(0o700);
        }
        dir.recursive(true)
            .create(parent)
            .map_err(|_| "Cannot create the vault directory.")?;
        let bytes = serde_json::to_vec(&self.header).map_err(|_| INVALID)?;
        self.tag = seal(key, self.header.header_nonce, &bytes, &[])?
            .try_into()
            .map_err(|_| INVALID)?;
        let mut temp =
            tempfile::NamedTempFile::new_in(parent).map_err(|_| "Cannot stage the vault file.")?;
        temp.write_all(MAGIC)
            .and_then(|_| temp.write_all(&(bytes.len() as u32).to_be_bytes()))
            .and_then(|_| temp.write_all(&bytes))
            .and_then(|_| temp.write_all(&self.tag))
            .and_then(|_| temp.write_all(&self.body))
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|_| "Cannot write the vault file.")?;
        // Reopen and authenticate the staged file before committing it.
        let staged = Self::open(temp.path())?;
        staged.verify(key)?;
        if staged.body != self.body || staged.tag != self.tag {
            return Err(INVALID.into());
        }
        if overwrite {
            temp.persist(&self.path)
                .map_err(|_| "Cannot replace the vault file.")?;
        } else {
            temp.persist_noclobber(&self.path)
                .map_err(|_| "Cannot create the vault file. Choose a new name.")?;
        }
        #[cfg(unix)]
        fs::File::open(parent)
            .and_then(|dir| dir.sync_all())
            .map_err(|_| "Vault replaced, but directory sync failed. Reopen before continuing.")?;
        Ok(())
    }
}

impl UnlockedVault {
    pub fn read(&self) -> Result<Zeroizing<Vec<u8>>> {
        self.vault.verify(&self.key)
    }

    pub fn lock(self) -> Vault {
        self.vault
    }

    fn commit(&mut self, mut header: Header, body: Vec<u8>, rollback: Option<&Path>) -> Result<()> {
        header.header_nonce = random()?;
        let mut next = Vault {
            path: self.vault.path.clone(),
            header,
            tag: [0; 16],
            body,
        };
        // A second app instance or a restored backup may have replaced the file.
        // Keep the advisory lock off the inode being replaced. Locking the vault
        // itself would also prevent a second verification handle on Windows.
        let mut options = fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let guard = options
            .create(true)
            .truncate(false)
            .write(true)
            .open(next.path.with_added_extension("lock"))
            .map_err(|_| "Cannot acquire a vault lock.")?;
        guard
            .try_lock()
            .map_err(|_| "Vault is busy. Retry after the other writer finishes.")?;
        let mut disk = Vault::open(&next.path)?;
        disk.verify(&self.key)?;
        if disk.tag != self.vault.tag || disk.body != self.vault.body {
            return Err("Vault changed. Reopen before saving.".into());
        }
        if let Some(path) = rollback {
            disk.path = path.into();
            disk.header.header_nonce = random()?;
            disk.persist(&self.key, false)
                .map_err(|_| "Could not secure the rollback copy. Original unchanged.")?;
            // Make a newly created backups directory durable before replacement.
            #[cfg(unix)]
            fs::File::open(parent(&next.path)).and_then(|dir| dir.sync_all())
                .map_err(|_| "Could not sync the rollback directory. Original unchanged.")?;
        }
        next.persist(&self.key, true)?;
        self.vault = next;
        Ok(())
    }

    pub fn save(&mut self, data: &[u8]) -> Result<()> {
        self.save_inner(data, None)
    }

    /// Replace an already validated payload, returning the encrypted prior generation.
    /// No automatic deletion: the owner must decide which snapshots to retain.
    pub fn replace_with_rollback(&mut self, data: &[u8]) -> Result<PathBuf> {
        let dir = self.vault.path.with_file_name("backups");
        if fs::symlink_metadata(&dir).is_ok_and(|m| !m.is_dir()) {
            return Err("Expected a private backup directory, not a file or link.".into());
        }
        let path = dir.join(format!("{}.slvault", URL_SAFE_NO_PAD.encode(random::<16>()?)));
        self.save_inner(data, Some(&path))?;
        Ok(path)
    }

    fn save_inner(&mut self, data: &[u8], rollback: Option<&Path>) -> Result<()> {
        if data.len() > LIMIT {
            return Err("Vault data exceeds 64 MiB.".into());
        }
        let mut header = self.vault.header.clone();
        header.body_nonce = random()?;
        let body = seal(&self.key, header.body_nonce, MAGIC, data)?;
        self.commit(header, body, rollback)
    }

    pub fn rewrap(&mut self, password: &str) -> Result<()> {
        let mut header = self.vault.header.clone();
        (header.key_mode, header.primary) = primary(&self.key, password)?;
        self.commit(header, self.vault.body.clone(), None)
    }

    /// Explicitly switch an unlocked vault to the current user's native store.
    /// Keep earlier keys: other encrypted snapshots may still depend on them.
    pub fn rewrap_os(&mut self) -> Result<()> {
        let kek = Zeroizing::new(random()?);
        let mut header = self.vault.header.clone();
        header.primary = wrap(&self.key, &kek, PRIMARY)?;
        let reference = credential_store::store(&kek[..], Scope::Vault)?;
        // Require a real store round-trip before replacing the previous slot.
        let slot = &header.primary;
        unseal(&os_key(&reference)?, slot.nonce, PRIMARY, &slot.wrapped)?;
        header.key_mode = Mode::Os { reference };
        self.commit(header, self.vault.body.clone(), None)
    }

    pub fn issue_recovery_key(&mut self) -> Result<Zeroizing<String>> {
        let secret = Zeroizing::new(random()?);
        let mut header = self.vault.header.clone();
        header.recovery = Some(wrap(&self.key, &secret, b"SLV1:recovery")?);
        self.commit(header, self.vault.body.clone(), None)?;
        Ok(Zeroizing::new(URL_SAFE_NO_PAD.encode(&secret[..])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_recovery_rewrap_and_lock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.slbackup");
        let data = br#"{"servers":[],"unknown":{"v":1}}"#;
        let mut v = Vault::create(&path, "sample phrase", data).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(Vault::open(&path).unwrap().unlock("incorrect").is_err());
        let recovery = v.issue_recovery_key().unwrap();
        let before = v.vault.body.clone();
        v.rewrap("next phrase").unwrap();
        assert_eq!(before, v.vault.body);
        assert!(Vault::open(&path).unwrap().unlock("sample phrase").is_err());
        let mut v = v.lock().unlock("next phrase").unwrap();
        let nonce = v.vault.header.body_nonce;
        v.save(data).unwrap();
        assert_ne!(nonce, v.vault.header.body_nonce);
        assert_ne!(before, v.vault.body);
        let recovered = Vault::open(&path).unwrap().recover(&recovery).unwrap();
        assert_eq!(&*recovered.read().unwrap(), data);
    }

    #[test]
    fn local_key_mode_is_explicit_and_authenticated_without_os_access() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.slvault");
        let mut v = Vault::create(&path, "sample phrase", b"data").unwrap();
        assert!(Vault::open(&path).unwrap().unlock_os().is_err()); // no OS reference
        let recovery = v.issue_recovery_key().unwrap();
        let key = Zeroizing::new(random().unwrap());
        let mut header = v.vault.header.clone();
        header.primary = wrap(&v.key, &key, PRIMARY).unwrap();
        header.key_mode = Mode::Os { reference: "synthetic".into() };
        v.commit(header, v.vault.body.clone(), None).unwrap();
        assert!(Vault::open(&path).unwrap().unlock("sample phrase").is_err());
        assert!(Vault::open(&path).unwrap().open_slot(&key, false).is_ok());
        let mut tampered = Vault::open(&path).unwrap();
        tampered.header.key_mode = Mode::Os { reference: "wrong".into() };
        assert!(tampered.recover(&recovery).is_err());
        let mut recovered = Vault::open(&path).unwrap().recover(&recovery).unwrap();
        recovered.rewrap("next phrase").unwrap();
        assert_eq!(&*recovered.lock().unlock("next phrase").unwrap().read().unwrap(), b"data");
    }

    #[test]
    fn replacing_snapshots_only_a_verified_current_generation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.slvault");
        let mut v = Vault::create(&path, "fixture", b"old").unwrap();
        let stale = Vault::open(&path).unwrap();
        let before = fs::read(&path).unwrap();
        let folder = dir.path().join("backups");
        fs::write(&folder, b"occupied").unwrap();
        assert!(v.replace_with_rollback(b"new").is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::rename(&folder, dir.path().join("other")).unwrap();
        let copy = v.replace_with_rollback(b"new").unwrap();
        assert_eq!(copy.parent(), Some(folder.as_path()));
        assert_eq!(&*Vault::open(&copy).unwrap().unlock("fixture").unwrap().read().unwrap(), b"old");
        assert!(stale.unlock("fixture").unwrap().replace_with_rollback(b"stale").is_err());
        assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
        assert_eq!(&*Vault::open(&path).unwrap().unlock("fixture").unwrap().read().unwrap(), b"new");
    }

    #[test]
    fn corruption_limits_and_failed_updates_preserve_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.slbackup");
        let mut v = Vault::create(&path, "sample phrase", b"[]").unwrap();
        let key = v.issue_recovery_key().unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(Vault::create(&path, "another", b"changed").is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let mut bad = Vault::open(&path).unwrap();
        bad.header.primary.wrapped[0] ^= 1;
        assert!(bad.recover(&key).is_err()); // recovery must also authenticate the primary slot
        let mut bad = Vault::open(&path).unwrap();
        let Mode::Password { argon2id, .. } = &mut bad.header.key_mode else { panic!() };
        argon2id[0] = u32::MAX;
        assert!(bad.unlock("sample phrase").is_err());
        for i in [0, 7, 8, bytes.len() - 1] {
            fs::write(&path, &bytes[..i]).unwrap();
            assert!(Vault::open(&path).and_then(|v| v.recover(&key)).is_err());
        }
        assert!(v.save(b"changed").is_err());
        assert_eq!(fs::read(&path).unwrap(), &bytes[..bytes.len() - 1]);
    }
}
