// Included in the native app modules and the isolated dispatcher fixture.

#[cfg(target_os = "linux")]
const PROTECTED_REOPEN: &str = "Protected settings need an authenticated reopen before saving.";

#[cfg(target_os = "linux")]
enum AppSettingsStorage {
    // A fresh install may have no profile inode during startup. Keep the
    // reservation from its first write through later edits and retries.
    Legacy(Option<launcher_core::vault::profile::LegacyAccess>),
    Protected(Box<ProtectedStartup>),
}

#[cfg(target_os = "linux")]
impl AppSettingsStorage {
    fn is_legacy(&self) -> bool {
        matches!(self, Self::Legacy(_))
    }

    fn reserve_legacy_write(&mut self, path: &std::path::Path) -> Result<(), String> {
        let Self::Legacy(lease) = self else { return Err(PROTECTED_REOPEN.into()) };
        // Acquire the new descriptor first: a failed retry must not
        // release the existing profile reservation.
        *lease = Some(launcher_core::vault::profile::LegacyAccess::for_save(path)
            .map_err(|_| "Legacy settings are protected, busy or unavailable.")?);
        Ok(())
    }
}

impl LauncherApp {
    /// A retired session is not an ordinary key-only editor. Even viewing
    /// an old draft must not give it permission to stage credentials.
    fn legacy_settings_mode(&self) -> Result<bool, String> {
        #[cfg(target_os = "linux")]
        if let AppSettingsStorage::Protected(protected) = &self.settings_storage {
            return protected.config().map(|_| false).ok_or_else(|| PROTECTED_REOPEN.into());
        }
        Ok(true)
    }

    /// Bypass routes must not invoke readable settings I/O, credential
    /// providers, or legacy helpers in either protected session state.
    fn require_legacy_settings_access(&self) -> Result<(), String> {
        if self.legacy_settings_mode()? {
            Ok(())
        } else {
            Err("This operation is not available while settings are protected.".into())
        }
    }

    // Protected mode never enters the legacy credential or file writer, even
    // after its protected session is retired. Publish only the acknowledged DTO.
    fn save_candidate(&mut self, cfg: &mut ConfigFile) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        if let AppSettingsStorage::Protected(protected) = &mut self.settings_storage {
            protected.save(cfg).map_err(|error| match error {
                ProtectedSaveFailure::InvalidSettings => {
                    "These settings cannot be saved in the protected vault."
                }
                ProtectedSaveFailure::ReopenRequired => PROTECTED_REOPEN,
            })?;
            cfg.clone_from(protected.config().ok_or(PROTECTED_REOPEN)?);
            return Ok(());
        }

        self.save_legacy_candidate(cfg)
    }
}
