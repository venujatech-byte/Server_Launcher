use super::*;
use std::io::{Read, Write};

fn parent(path: &Path) -> &Path {
    path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

pub(super) fn input_file(path: &Path) -> Result<fs::File> {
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

const MAX_HEADER_LEN: usize = 8192;
pub(super) const MAX_ENVELOPE_LEN: u64 = (8 + MAX_HEADER_LEN + 16 + LIMIT + 16) as u64;

pub(super) struct Envelope {
    pub(super) header: Header,
    pub(super) tag: [u8; 16],
    pub(super) body: Vec<u8>,
}

pub(super) fn read_envelope(mut file: impl Read) -> Result<Envelope> {
    let mut prefix = [0; 8];
    file.read_exact(&mut prefix).map_err(|_| INVALID)?;
    let n = u32::from_be_bytes(prefix[4..].try_into().map_err(|_| INVALID)?) as usize;
    if &prefix[..4] != MAGIC || n > MAX_HEADER_LEN {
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
    Ok(Envelope { header, tag, body })
}

pub(super) fn write_envelope(
    mut writer: impl Write,
    header: &Header,
    body: &[u8],
    key: &Key,
) -> Result<[u8; 16]> {
    let bytes = serde_json::to_vec(header).map_err(|_| INVALID)?;
    if bytes.len() > MAX_HEADER_LEN {
        return Err(INVALID.into());
    }
    let tag: [u8; 16] = seal(key, header.header_nonce, &bytes, &[])?
        .try_into()
        .map_err(|_| INVALID)?;
    writer.write_all(MAGIC)
        .and_then(|_| writer.write_all(&(bytes.len() as u32).to_be_bytes()))
        .and_then(|_| writer.write_all(&bytes))
        .and_then(|_| writer.write_all(&tag))
        .and_then(|_| writer.write_all(body))
        .map_err(|_| "Cannot write the vault file.")?;
    Ok(tag)
}

#[cfg(target_os = "linux")]
pub(super) fn authenticate_password(
    file: &fs::File,
    password: &str,
) -> Result<(Envelope, Key, Zeroizing<Vec<u8>>)> {
    let envelope = read_envelope(file)?;
    let kek = derive(&envelope.header.key_mode, password)?;
    let key = unwrap_slot(&envelope.header.primary, &kek, PRIMARY)?;
    let data = authenticate_payload(&envelope.header, &envelope.tag, &envelope.body, &key)?;
    Ok((envelope, key, data))
}

#[cfg(target_os = "linux")]
pub(super) fn read_password_payload(file: &fs::File, password: &str) -> Result<Zeroizing<Vec<u8>>> {
    authenticate_password(file, password).map(|(_, _, data)| data)
}

impl Vault {
    /// Preserve an explicit legacy source byte-for-byte in an encrypted archive.
    /// The original is never altered. This does not resolve OS credential
    /// references and cannot mark the archived settings active.
    pub fn archive_legacy(
        source: &Path,
        archive: &Path,
        password: &str,
        validate: impl FnOnce(&[u8]) -> Result<()>,
    ) -> Result<()> {
        if !archive.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("slarchive")) {
            return Err("Choose a new .slarchive file for the encrypted legacy copy.".into());
        }
        let original = read_legacy(source)?;
        validate(&original)?;
        Self::create(archive, password, &original)?;
        if Self::open(archive)?.unlock(password)?.read()? != original {
            return Err("The saved archive did not match the legacy settings.".into());
        }
        if read_legacy(source)? != original {
            return Err("Legacy settings changed during archival. Keep the original and retry with a new name.".into());
        }
        Ok(())
    }

    pub fn open(path: &Path) -> Result<Self> {
        let Envelope { header, tag, body } = read_envelope(input_file(path)?)?;
        Ok(Self {
            path: path.into(),
            header,
            tag,
            body,
        })
    }

    pub(super) fn persist(&mut self, key: &Key, overwrite: bool) -> Result<()> {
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
        let mut temp =
            tempfile::NamedTempFile::new_in(parent).map_err(|_| "Cannot stage the vault file.")?;
        self.tag = write_envelope(&mut temp, &self.header, &self.body, key)?;
        temp.as_file().sync_all().map_err(|_| "Cannot write the vault file.")?;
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

pub(super) fn writer_guard(path: &Path) -> Result<fs::File> {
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
        .open(path.with_added_extension("lock"))
        .map_err(|_| "Cannot acquire a vault lock.")?;
    guard
        .try_lock()
        .map_err(|_| "Vault is busy. Retry after the other writer finishes.")?;
    Ok(guard)
}

pub(super) struct Backup<'a> {
    pub(super) path: &'a Path,
    pub(super) managed: Option<ManagedSnapshot>,
}

impl UnlockedVault {
    pub(super) fn commit(&mut self, header: Header, body: Vec<u8>, rollback: Option<Backup<'_>>) -> Result<()> {
        self.commit_guarded(header, body, rollback).map(drop)
    }

    pub(super) fn verified_disk_generation(&self) -> Result<Vault> {
        let disk = Vault::open(&self.vault.path)?;
        disk.verify(&self.key)?;
        if disk.tag != self.vault.tag || disk.body != self.vault.body {
            return Err("Vault changed. Reopen before saving.".into());
        }
        Ok(disk)
    }

    // Slot changes must hold the same writer lease through a fresh, independent unlock.
    pub(super) fn commit_guarded(&mut self, mut header: Header, body: Vec<u8>, backup: Option<Backup<'_>>) -> Result<fs::File> {
        header.header_nonce = random()?;
        // Any explicit edit (even a key-slot edit) creates an ordinary live
        // record. Only the automatic-copy branch below sets a managed role.
        header.managed_v1 = None;
        let mut next = Vault {
            path: self.vault.path.clone(),
            header,
            tag: [0; 16],
            body,
        };
        let guard = writer_guard(&next.path)?;
        let mut disk = self.verified_disk_generation()?;
        if let Some(backup) = backup {
            disk.path = backup.path.into();
            disk.header.header_nonce = random()?;
            disk.header.managed_v1 = backup.managed;
            disk.persist(&self.key, false)
                .map_err(|_| "Could not secure the backup copy. Original unchanged.")?;
            // Make a newly created backups directory durable before replacing the vault.
            #[cfg(unix)]
            fs::File::open(parent(&next.path)).and_then(|dir| dir.sync_all())
                .map_err(|_| "Could not sync the backup directory. Original unchanged.")?;
        }
        next.persist(&self.key, true)?;
        self.vault = next;
        Ok(guard)
    }
}
