use super::*;
use crate::vault::history::scan::{file_stamp, managed_id, Stamp, KEEP};
use std::{ffi::OsStr, io::Read, os::unix::ffi::OsStrExt};

pub(super) struct Published {
    pub(super) vault: File,
    pub(super) directory: File,
    pub(super) file: File,
    pub(super) version: Metadata,
    pub(super) component: CString,
    pub(super) managed: ManagedSnapshot,
    pub(super) proof: Proof,
}

#[derive(PartialEq, Eq)]
pub struct AutomaticSnapshot {
    component: CString,
    stamp: Stamp,
    proof: Proof,
}

impl AutomaticSnapshot {
    pub fn modified(&self) -> std::time::SystemTime {
        self.stamp.modified
    }

    /// Authenticate again before review. The same name and even the same
    /// bytes on another inode are not the generation the user selected.
    pub fn authenticate(
        &self,
        session: &ProtectedProfileSession,
    ) -> Result<ProtectedRestoreSource> {
        let source = session
            .authenticate_automatic_snapshot(OsStr::from_bytes(self.component.to_bytes()))?;
        if self.proof != source.proof
            || self.stamp != file_stamp(&source.generation).map_err(|_| REOPEN)?
        {
            return Err("Automatic backup changed. Refresh the list and review it again.".into());
        }
        Ok(source)
    }
}

impl ProtectedProfileSession {
    /// Newest first. Do not create a directory, expose paths, or return a
    /// partial list if scope, authentication or the bounded scan fails.
    pub fn automatic_snapshots(&self) -> Result<Vec<AutomaticSnapshot>> {
        self.verify_current()?;
        let vault = self.vault_directory()?;
        let directory = match read_history(&vault) {
            Ok(directory) => directory,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(_) => return Err(REOPEN.into()),
        };
        let stamp = directory_stamp(&directory)?;
        let mut copies = scan(
            &directory,
            history_owner(&vault)?,
            &self.key,
            Limits::DEFAULT,
        )?;
        self.verify_current()?;
        check_history(&vault, &private_directory(&directory).map_err(|_| REOPEN)?)?;
        if directory_stamp(&directory)? != stamp {
            return Err(REOPEN.into());
        }
        copies.reverse();
        Ok(copies)
    }

    /// This runs under the same owned profile/root leases as the save.
    /// Failed/incomplete scans never authorize deletion. An interruption after
    /// deletion begins may leave extra generations, not an unconfirmed save.
    pub(super) fn trim_history(&self, published: &Published, limits: Limits) -> Result<()> {
        let Published {
            vault,
            directory,
            file,
            version,
            component,
            managed,
            proof,
        } = published;
        check_history(vault, version)?;
        let stamp = directory_stamp(directory)?;
        let observed = scan(directory, managed.owner, &self.key, limits)?;
        let current = observed
            .iter()
            .find(|entry| entry.component == *component)
            .ok_or(REOPEN)?;
        if current.proof != *proof
            || current.stamp
                != file_stamp(&file.metadata().map_err(|_| REOPEN)?).map_err(|_| REOPEN)?
        {
            return Err(REOPEN.into());
        }
        let excess = observed.len().saturating_sub(KEEP);
        if excess == 0 {
            return Ok(());
        }
        if scan(directory, managed.owner, &self.key, limits)? != observed
            || directory_stamp(directory)? != stamp
        {
            return Err(REOPEN.into());
        }
        check_history(vault, version)?;
        self.verify_current()?;
        read_named(directory, component, file, proof)?;
        if directory_stamp(directory)? != stamp {
            return Err(REOPEN.into());
        }

        for entry in observed
            .iter()
            .filter(|entry| entry.component != *component)
            .take(excess)
        {
            check_history(vault, version)?;
            let named = open_at(directory, &entry.component, libc::O_PATH).map_err(|_| REOPEN)?;
            if file_stamp(&named.metadata().map_err(|_| REOPEN)?).map_err(|_| REOPEN)?
                != entry.stamp
            {
                return Err(REOPEN.into());
            }
            // SAFETY: directory is a held verified private inode. The filename
            // and generation were authorized by two complete authenticated
            // scans and checked above. Advisory leases only coordinate peers
            // that participate; they are not a same-UID race defense.
            if unsafe { libc::unlinkat(directory.as_raw_fd(), entry.component.as_ptr(), 0) } != 0 {
                return Err(REOPEN.into());
            }
        }
        directory.sync_all().map_err(|_| REOPEN)?;
        check_history(vault, version)?;
        read_named(directory, component, file, proof)?;
        Ok(())
    }
}

fn directory_stamp(directory: &File) -> Result<Stamp> {
    Stamp::of(&private_directory(directory).map_err(|_| REOPEN)?).map_err(|_| REOPEN.into())
}

fn scan(
    directory: &File,
    owner: [u8; 16],
    key: &Key,
    limits: Limits,
) -> Result<Vec<AutomaticSnapshot>> {
    let prefix = ManagedSnapshot::prefix(&owner);
    let mut remaining = limits.bytes;
    let mut entries = 0;
    let mut eligible = Vec::new();
    let mut reader = Entries::new(directory).map_err(|_| REOPEN)?;
    while let Some(name) = reader.next().map_err(|_| REOPEN)? {
        if name == c"." || name == c".." {
            continue;
        }
        entries += 1;
        if entries > limits.entries || name == STAGE {
            return Err(REOPEN.into());
        }
        let Some(id) = managed_id(OsStr::from_bytes(name.to_bytes()), &prefix) else {
            continue;
        };
        let (_, envelope, stamp) = read_candidate(directory, name, &mut remaining)?;
        if envelope.header.managed_v1 != Some(ManagedSnapshot { owner, id }) {
            continue;
        }
        authenticate_payload(&envelope.header, &envelope.tag, &envelope.body, key)?;
        eligible.push(AutomaticSnapshot {
            component: name.to_owned(),
            stamp,
            proof: Proof::of(&envelope)?,
        });
    }
    eligible.sort_unstable_by(|a, b| {
        (&a.stamp.modified, &a.component).cmp(&(&b.stamp.modified, &b.component))
    });
    Ok(eligible)
}

pub(super) fn read_candidate(
    directory: &File,
    name: &CStr,
    remaining: &mut u64,
) -> Result<(File, Envelope, Stamp)> {
    let stamp = |file: &File| file_stamp(&file.metadata().map_err(|_| REOPEN)?).map_err(|_| REOPEN);
    let before = open_at(directory, name, libc::O_PATH).map_err(|_| REOPEN)?;
    let expected = stamp(&before)?;
    if expected.len > MAX_ENVELOPE_LEN {
        return Err(REOPEN.into());
    }
    *remaining = remaining.checked_sub(expected.len).ok_or(REOPEN)?;
    let file = open_at(directory, name, libc::O_RDONLY | libc::O_NONBLOCK).map_err(|_| REOPEN)?;
    if stamp(&file)? != expected {
        return Err(REOPEN.into());
    }
    let mut bounded = (&file).take(expected.len);
    let envelope = read_envelope(&mut bounded).map_err(|_| REOPEN)?;
    let named = open_at(directory, name, libc::O_PATH).map_err(|_| REOPEN)?;
    if bounded.limit() != 0 || stamp(&file)? != expected || stamp(&named)? != expected {
        return Err(REOPEN.into());
    }
    Ok((file, envelope, expected))
}

struct Entries(*mut libc::DIR);

impl Entries {
    fn new(dir: &File) -> io::Result<Self> {
        // Open an independent directory description so the second scan starts
        // from the beginning; fdopendir assumes ownership only on success.
        let opened = open_at(dir, c".", libc::O_RDONLY | libc::O_DIRECTORY)?;
        // SAFETY: opened owns a valid directory fd.
        let stream = unsafe { libc::fdopendir(opened.as_raw_fd()) };
        if stream.is_null() {
            return Err(io::Error::last_os_error());
        }
        std::mem::forget(opened);
        Ok(Self(stream))
    }

    fn next(&mut self) -> io::Result<Option<&CStr>> {
        // SAFETY: exclusive borrowing bounds the name lifetime to this read.
        // readdir uses this thread's errno to distinguish failure from EOF.
        unsafe {
            *libc::__errno_location() = 0;
            let entry = libc::readdir(self.0);
            if entry.is_null() {
                let error = io::Error::last_os_error();
                return if error.raw_os_error() == Some(0) {
                    Ok(None)
                } else {
                    Err(error)
                };
            }
            Ok(Some(CStr::from_ptr((*entry).d_name.as_ptr())))
        }
    }
}

impl Drop for Entries {
    fn drop(&mut self) {
        // SAFETY: this object exclusively owns the stream and its fd.
        unsafe { libc::closedir(self.0) };
    }
}

#[cfg(test)]
#[path = "profile_retention_fixture.rs"]
mod tests;
