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
use std::{fs, path::{Path, PathBuf}};
use zeroize::Zeroizing;

mod file;
mod history;
pub mod profile;
mod recovery;
#[cfg(test)]
mod tests;
pub use file::read_legacy;
pub use history::SnapshotSave;
pub use recovery::{KeyChangeError, KeyChangeOutcome, RecoveryConfirmation, RecoveryProposal};

type Key = Zeroizing<[u8; 32]>;
type Nonce = [u8; 24];
type Result<T> = std::result::Result<T, String>;
const MAGIC: &[u8; 4] = b"SLV1";
const PRIMARY: &[u8] = b"SLV1:primary";
const RECOVERY: &[u8] = b"SLV1:recovery";
#[cfg(target_os = "linux")]
const CONVENIENCE: &[u8] = b"SLV1:convenience";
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

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManagedSnapshot {
    owner: [u8; 16],
    id: [u8; 16],
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    key_mode: Mode,
    primary: Slot,
    recovery: Option<Slot>,
    body_nonce: Nonce,
    header_nonce: Nonce,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    managed_v1: Option<ManagedSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    convenience: Option<ConvenienceSlot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reveal_pin: Option<ConvenienceSlot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConvenienceMode {
    Password,
    Pin,
    Automatic,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConvenienceSlot {
    mode: ConvenienceMode,
    reference: String,
    slot: Slot,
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
    last_snapshot: Option<std::time::Instant>,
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

fn unwrap_slot(slot: &Slot, kek: &Key, label: &[u8]) -> Result<Key> {
    let raw = unseal(kek, slot.nonce, label, &slot.wrapped)?;
    Ok(Zeroizing::new(raw[..].try_into().map_err(|_| INVALID)?))
}

fn authenticate_payload(
    header: &Header,
    tag: &[u8; 16],
    body: &[u8],
    key: &Key,
) -> Result<Zeroizing<Vec<u8>>> {
    let bytes = serde_json::to_vec(header).map_err(|_| INVALID)?;
    unseal(key, header.header_nonce, &bytes, tag)?;
    unseal(key, header.body_nonce, MAGIC, body)
}

fn primary(key: &Key, password: &str) -> Result<(Mode, Slot)> {
    let mode = Mode::Password {
        argon2id: KDF,
        salt: random()?,
    };
    let slot = wrap(key, &derive(&mode, password)?, PRIMARY)?;
    Ok((mode, slot))
}

fn new_password_contents(password: &str, data: &[u8]) -> Result<(Header, Vec<u8>, Key)> {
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
        managed_v1: None,
        convenience: None,
        reveal_pin: None,
    };
    let body = seal(&key, header.body_nonce, MAGIC, data)?;
    Ok((header, body, key))
}

impl Vault {
    pub fn create(path: &Path, password: &str, data: &[u8]) -> Result<UnlockedVault> {
        let (header, body, key) = new_password_contents(password, data)?;
        let mut vault = Self {
            path: path.into(),
            header,
            tag: [0; 16],
            body,
        };
        vault.persist(&key, false)?;
        Ok(UnlockedVault { vault, key, last_snapshot: None })
    }

    fn verify(&self, key: &Key) -> Result<Zeroizing<Vec<u8>>> {
        authenticate_payload(&self.header, &self.tag, &self.body, key)
    }

    fn verify_slot(&self, slot: &Slot, kek: &Key, label: &[u8]) -> Result<Key> {
        let key = unwrap_slot(slot, kek, label)?;
        self.verify(&key)?;
        Ok(key)
    }

    fn open_slot(self, kek: &Key, recovery: bool) -> Result<UnlockedVault> {
        let (slot, label) = if recovery {
            (self.header.recovery.as_ref().ok_or(INVALID)?, RECOVERY)
        } else {
            (&self.header.primary, PRIMARY)
        };
        let key = self.verify_slot(slot, kek, label)?;
        Ok(UnlockedVault { vault: self, key, last_snapshot: None })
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
        self.open_slot(&recovery::decode(recovery.trim())?, true)
    }
}

impl UnlockedVault {
    pub fn read(&self) -> Result<Zeroizing<Vec<u8>>> {
        self.vault.verify(&self.key)
    }

    pub fn lock(self) -> Vault {
        self.vault
    }

    pub fn save(&mut self, data: &[u8]) -> Result<()> {
        self.save_inner(data, None).map(drop)
    }

    /// Replace an already validated payload, returning the encrypted prior generation.
    /// No automatic deletion: the owner must decide which snapshots to retain.
    pub fn replace_with_rollback(&mut self, data: &[u8]) -> Result<PathBuf> {
        let path = self.manual_backup_path()?;
        self.save_inner(data, Some(file::Backup { path: &path, managed: None }))?;
        Ok(path)
    }

    /// Restore the exact authenticated generation already selected by the caller.
    /// Only an encrypted destination is accepted. The schema check must validate
    /// the complete payload without changing application state.
    pub fn restore_with_rollback(
        &mut self,
        source: &UnlockedVault,
        validate: impl FnOnce(&[u8]) -> Result<()>,
    ) -> Result<SnapshotSave> {
        let data = source.read()?;
        validate(&data)?;
        let path = self.replace_with_rollback(&data)?;
        Ok(SnapshotSave { snapshot: Some(path), cleanup_incomplete: false })
    }

    fn save_inner(&mut self, data: &[u8], backup: Option<file::Backup<'_>>) -> Result<fs::File> {
        if data.len() > LIMIT {
            return Err("Vault data exceeds 64 MiB.".into());
        }
        let mut header = self.vault.header.clone();
        header.body_nonce = random()?;
        let body = seal(&self.key, header.body_nonce, MAGIC, data)?;
        self.commit_guarded(header, body, backup)
    }

    /// Low-level envelope conversion (including recovered OS-key archives).
    /// For a live password profile, use `change_password` to require reauthentication.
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

    // Test setup only: real issuance must wait for an explicit confirmation.
    #[cfg(test)]
    fn issue_recovery_key(&mut self) -> Result<Zeroizing<String>> {
        let secret = Zeroizing::new(random()?);
        let mut header = self.vault.header.clone();
        header.recovery = Some(wrap(&self.key, &secret, RECOVERY)?);
        self.commit(header, self.vault.body.clone(), None)?;
        Ok(Zeroizing::new(URL_SAFE_NO_PAD.encode(&secret[..])))
    }
}
