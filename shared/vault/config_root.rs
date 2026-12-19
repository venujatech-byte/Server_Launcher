//! Resolve Linux profile storage before deciding which startup paths can run.
use super::{open_at, owned_directory, same_inode, unsafe_layout, ColdProfile};
use std::{
    ffi::{CString, OsStr},
    fs::{File, OpenOptions},
    io,
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path, PathBuf},
};

/// Historical lexical selector only. An absent or relative XDG override uses
/// absolute HOME/.config; an absolute override wins even if its I/O fails.
/// This function does not open anything or confer protected eligibility.
pub fn linux_config_home(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    xdg.map(Path::new)
        .filter(|path| path.is_absolute())
        .map(Path::to_path_buf)
        .or_else(|| {
            home.map(Path::new)
                .filter(|path| path.is_absolute())
                .map(|path| path.join(".config"))
        })
}

pub enum ConfigRootResolution {
    /// The old lexical selector has no per-user root. No protected or
    /// helper eligibility can be inferred for any other profile here.
    NoAbsoluteSelection,
    /// First use below verified ancestors, without a directory to reserve
    /// yet. No directory is created and no reusable lease has been granted.
    MissingRoot,
    Resolved(ConfigRoot),
}

/// A checked Linux config-home path and a pinned directory inode. Only local
/// cooperative directory leases are supported. Keep the resolved capability
/// through startup; checking it does not exclude old executables or writers
/// that bypass the protocol. In particular, setup may not treat a failed
/// resolve/recheck as authority to open legacy settings.
pub struct ConfigRoot {
    path: PathBuf,
    directory: File,
}

impl ConfigRoot {
    /// The canonical name below this root. Callers still need a lease to read it.
    pub fn legacy_settings_path(&self) -> PathBuf {
        self.path.join("server-launcher").join("servers.json")
    }

    pub fn resolve(xdg: Option<&OsStr>, home: Option<&OsStr>) -> io::Result<ConfigRootResolution> {
        let Some(path) = linux_config_home(xdg, home) else {
            return Ok(ConfigRootResolution::NoAbsoluteSelection);
        };
        match open_root(&path) {
            Ok(directory) => {
                let root = Self { path, directory };
                root.recheck()?;
                Ok(ConfigRootResolution::Resolved(root))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok(ConfigRootResolution::MissingRoot)
            }
            Err(error) => Err(error),
        }
    }

    /// Reopen the exact selected name without links, and match the held inode.
    /// Repeat after slow admission/authentication, before using the result.
    pub fn recheck(&self) -> io::Result<()> {
        self.current().map(drop)
    }

    pub(super) fn current(&self) -> io::Result<File> {
        let current = open_root(&self.path)?;
        same_inode(
            &owned_directory(&self.directory)?,
            &owned_directory(&current)?,
        )?;
        Ok(current)
    }

    /// Hold the exact selected config-home exclusively through user review;
    /// never grant migration on a missing or unchecked root.
    pub(super) fn reserve_activation_root(&self) -> io::Result<File> {
        let held = open_at(&self.current()?, c".", libc::O_RDONLY | libc::O_DIRECTORY)?;
        held.try_lock().map_err(io::Error::from)?;
        same_inode(&owned_directory(&held)?, &owned_directory(&self.directory)?)?;
        self.recheck()?;
        Ok(held)
    }

    /// No decryption or plaintext reads. Ambient helpers may only take the
    /// legacy route with a held Inactive lease; Protected and any error deny
    /// ambient legacy access. An inherited helper grant is a separate policy.
    pub fn cold_profile(&self) -> io::Result<ColdProfile> {
        let profile = ColdProfile::open(&self.directory, self.current()?)?;
        self.recheck()?;
        Ok(profile)
    }
}

fn open_root(path: &Path) -> io::Result<File> {
    // Validate the complete lexical spelling before returning MissingRoot
    // even when an earlier component is absent.
    if !path.is_absolute()
        || path.as_os_str().as_bytes().contains(&0)
        || path.components().any(|part| part == Component::ParentDir)
    {
        return Err(unsafe_layout());
    }
    let mut directory = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open("/")?;
    // SAFETY: geteuid has no arguments.
    let uid = unsafe { libc::geteuid() };
    for part in path.components() {
        let Component::Normal(part) = part else {
            continue;
        };
        let ancestor = directory.metadata()?;
        let root_sticky = ancestor.uid() == 0 && ancestor.mode() & 0o1000 != 0;
        if !ancestor.is_dir()
            || ancestor.nlink() == 0
            || (ancestor.uid() != 0 && ancestor.uid() != uid)
            || (ancestor.mode() & 0o022 != 0 && !root_sticky)
        {
            return Err(unsafe_layout());
        }
        let name = CString::new(part.as_bytes()).map_err(|_| unsafe_layout())?;
        directory = open_at(&directory, &name, libc::O_PATH | libc::O_DIRECTORY)?;
    }
    owned_directory(&directory)?;
    Ok(directory)
}

#[cfg(test)]
#[path = "config_root_fixture.rs"]
mod tests;
