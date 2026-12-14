// Included in the native app modules and the isolated dispatcher fixture.

#[cfg(target_os = "linux")]
const PROTECTED_REOPEN: &str = "Protected settings need an authenticated reopen before saving.";

#[cfg(target_os = "linux")]
enum AppSettingsStorage {
    Legacy,
    Protected(Box<ProtectedStartup>),
}

#[cfg(target_os = "linux")]
impl AppSettingsStorage {
    fn is_legacy(&self) -> bool {
        matches!(self, Self::Legacy)
    }
}

impl LauncherApp {
    /// Bypass routes must not invoke readable settings I/O, credential
    /// providers, or legacy helpers in either protected session state.
    fn require_legacy_settings_access(&self) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        if let AppSettingsStorage::Protected(protected) = &self.settings_storage {
            return Err(if protected.config().is_some() {
                "This operation is not available while settings are protected."
            } else {
                PROTECTED_REOPEN
            }.into());
        }

        Ok(())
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
