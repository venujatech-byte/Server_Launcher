use super::{admission, PortableBackup};
use crate::config::ConfigFile;
use launcher_core::vault::profile::{
    ColdProfile, ConfigRoot, InactiveProfileLease, ProtectedProfileSession,
};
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

/// The admitted typed payload and its authenticated storage session travel
/// together. A failed storage operation retires this protected app state.
pub(crate) struct ProtectedStartup {
    config: ConfigFile,
    storage: Option<ProtectedProfileSession>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ProtectedSaveFailure {
    InvalidSettings,
    ReopenRequired,
}

impl ProtectedStartup {
    pub(crate) fn config(&self) -> Option<&ConfigFile> {
        self.storage.as_ref().map(|_| &self.config)
    }

    pub(crate) fn into_parts(
        self,
    ) -> Result<(ConfigFile, ProtectedProfileSession), ProtectedSaveFailure> {
        self.storage
            .map(|storage| (self.config, storage))
            .ok_or(ProtectedSaveFailure::ReopenRequired)
    }

    pub(crate) fn save(&mut self, candidate: &ConfigFile) -> Result<(), ProtectedSaveFailure> {
        use ProtectedSaveFailure::{InvalidSettings, ReopenRequired};
        if self.storage.is_none() {
            return Err(ReopenRequired);
        }
        // Inline SSH passwords deliberately do not serialize. Refuse them
        // before serialization rather than accepting a silently lossy save.
        if candidate
            .ssh_hosts
            .iter()
            .any(|host| !host.password.is_empty())
        {
            return Err(InvalidSettings);
        }
        let encoded = Zeroizing::new(serde_json::to_vec(candidate).map_err(|_| InvalidSettings)?);
        let admitted = admission::admit_for_runtime(&encoded).map_err(|_| InvalidSettings)?;
        let payload = admission::encode(&admitted).map_err(|_| InvalidSettings)?;
        let storage = self.storage.take().ok_or(ReopenRequired)?;
        self.storage = Some(storage.save(&payload).map_err(|_| ReopenRequired)?);
        self.config = admitted.config;
        Ok(())
    }
}

impl ColdStartup {
    /// Call before constructing LauncherApp or touching any ambient settings.
    /// Once a per-user root is selected, admission failure is never legacy.
    pub(crate) fn admit(root: &ConfigRoot, password: Option<&str>) -> Self {
        let startup = Self::from_profile(root.cold_profile(), password);
        // Authentication and DTO validation may take time. Do not return a
        // session (or a legacy lease) if the selected path now names another
        // root or has become unsafe. The returned session owns its leases.
        if root.recheck().is_err() {
            Self::Blocked(ColdStartupBlock::Storage)
        } else {
            startup
        }
    }

    fn from_profile(profile: std::io::Result<ColdProfile>, password: Option<&str>) -> Self {
        let storage = match profile {
            Ok(ColdProfile::Inactive(lease)) => return Self::Inactive(lease),
            Ok(ColdProfile::Protected(lease)) => lease,
            Err(_) => return Self::Blocked(ColdStartupBlock::Storage),
        };
        let Some(password) = password else {
            return Self::Blocked(ColdStartupBlock::UnlockRequired);
        };
        let (storage, data) = match storage.unlock(password) {
            Ok(open) => open,
            Err(_) => return Self::Blocked(ColdStartupBlock::Authentication),
        };
        match admitted_config(&data) {
            Ok(config) => Self::Active(Box::new(ProtectedStartup {
                config,
                storage: Some(storage),
            })),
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
