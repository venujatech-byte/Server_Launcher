use super::{admission, PortableBackup};
use crate::config::ConfigFile;
use launcher_core::vault::profile::{ColdProfile, InactiveProfileLease, ProtectedProfileLease};
use std::fs::File;
use zeroize::Zeroizing;

/// Only the explicitly inactive outcome authorizes the ordinary legacy
/// loader. Unknown storage, missing factors, and invalid protected data do not.
pub(crate) enum ColdStartup {
    Inactive(InactiveProfileLease),
    Blocked(ColdStartupBlock),
    Active(Box<ProtectedStartup>),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ColdStartupBlock {
    Storage,
    UnlockRequired,
    Authentication,
    InvalidSettings,
}

/// The typed payload and its storage lease travel together into the app.
/// This is read-only admission; it does not establish an encrypted save route.
pub(crate) struct ProtectedStartup {
    config: ConfigFile,
    storage: ProtectedProfileLease,
}

impl ProtectedStartup {
    pub(crate) fn into_parts(self) -> (ConfigFile, ProtectedProfileLease) {
        (self.config, self.storage)
    }
}

impl ColdStartup {
    pub(crate) fn admit(trusted_root: &File, current_root: File, password: Option<&str>) -> Self {
        let storage = match ColdProfile::open(trusted_root, current_root) {
            Ok(ColdProfile::Inactive(lease)) => return Self::Inactive(lease),
            Ok(ColdProfile::Protected(lease)) => lease,
            Err(_) => return Self::Blocked(ColdStartupBlock::Storage),
        };
        let Some(password) = password else {
            return Self::Blocked(ColdStartupBlock::UnlockRequired);
        };
        let data = match storage.read_with_password(password) {
            Ok(data) => data,
            Err(_) => return Self::Blocked(ColdStartupBlock::Authentication),
        };
        match admitted_config(&data) {
            Ok(config) => Self::Active(Box::new(ProtectedStartup { config, storage })),
            Err(_) => Self::Blocked(ColdStartupBlock::InvalidSettings),
        }
    }
}

fn admitted_config(authenticated: &[u8]) -> Result<ConfigFile, String> {
    let portable = PortableBackup::from_bytes(authenticated)?;
    if portable
        .credentials
        .values()
        .any(|entry| !entry.ssh.is_empty() || !entry.rdp.is_empty() || !entry.vnc.is_empty())
    {
        return Err(admission::SECRETS.into());
    }
    let encoded =
        Zeroizing::new(serde_json::to_vec(&portable.config).map_err(|_| admission::INVALID)?);
    drop(portable);
    let admitted = admission::admit_for_runtime(&encoded)?;
    // Exact canonical comparison rejects ignored fields, duplicate keys,
    // unsupported credential material, and defaults the live app would
    // silently normalize. This is the schema produced by cold activation.
    if admission::encode(&admitted)?.as_slice() != authenticated {
        return Err(admission::LOSSY.into());
    }
    Ok(admitted.config)
}
