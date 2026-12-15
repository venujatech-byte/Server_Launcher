mod runtime_settings { include!("storage/runtime_settings.rs"); }
include!("storage/startup.rs");
#[cfg(target_os = "linux")]
use storage_backup::cold_startup::{ProtectedSaveFailure, ProtectedStartup};
#[cfg(target_os = "linux")]
pub(crate) use storage_backup::cold_startup::ProtectedPinReview;
include!("storage/settings_write_dispatch.rs");

impl LauncherApp {
    fn legacy_settings_action_allowed(&mut self) -> bool {
        if let Err(error) = self.require_legacy_settings_access() {
            self.import_status_msg = Some((error, true, Instant::now()));
            return false;
        }

        true
    }

    fn settings_autostart_enabled(&self) -> bool {
        if self.require_legacy_settings_access().is_ok() {
            crate::autostart::is_app_autostart_enabled()
        } else {
            self.app_autostart
        }
    }

    fn build_config_snapshot(&self, ssh_hosts: Vec<SshRemoteHost>) -> ConfigFile {
        let (theme, journal_refresh_interval) = runtime_settings::RuntimeSettings {
            theme: self.theme,
            journal_refresh_interval: self.journal_refresh_interval,
        }.saved_fields();
        let package_downloads = crate::apps::package_history::save_endpoints(
            &self.apps_manager, &self.remote_apps_managers, crate::apps::AppsManagerState::downloads,
        );
        ConfigFile {
            servers: self.services.iter().map(|s| s.config.clone()).collect(),
            server_tab_order: self.server_tab_order.clone(),
            ssh_hosts,
            docker_sudo_hosts: self.docker_page.sudo_hosts().clone(),
            adb_devices: self.adb_devices.clone(),
            scripts: self.scripts.clone(),
            saved_commands: self.saved_commands.clone(),
            package_downloads,
            theme,
            accent_color: self.custom_accent_color.clone(),
            app_autostart: self.app_autostart,
            journal_refresh_interval,
            ssh_idle: self.ssh_idle,
            ssh_probe_timeouts: self.ssh_probe_timeouts,
            remote_desktop: self.remote_desktop_settings.clone(),
            logs: self.log_settings,
            extra: self.config_extra.clone(),
        }
    }

    fn persist_config(&mut self) {
        self.try_persist_config();
    }

    fn try_persist_config(&mut self) -> bool {
        let mut cfg = self.build_config_snapshot(self.ssh_hosts.clone());
        if let Err(error) = self.save_candidate(&mut cfg) {
            self.import_status_msg = Some((error, true, Instant::now()));
            return false;
        }
        self.ssh_hosts = cfg.ssh_hosts;
        true
    }

    // Legacy credential staging and plaintext storage only. This is never
    // called by the protected settings branch.
    fn save_legacy_candidate(&mut self, cfg: &mut ConfigFile) -> Result<(), String> {
        use crate::ssh_credentials::{binding, discard, protect};
        if let Some(error) = &self.config_load_error {
            return Err(format!("{error}. Restore the settings file and restart before saving."));
        }
        #[cfg(target_os = "linux")]
        self.settings_storage.reserve_legacy_write(&self.config_path)?;
        let mut staged = Vec::new();
        let mut passwords = Vec::with_capacity(cfg.ssh_hosts.len());
        for host in &mut cfg.ssh_hosts {
            let password = zeroize::Zeroizing::new(std::mem::take(&mut host.password));
            if !password.is_empty() && host.credential_ref.is_none() {
                match protect(&password, &binding(host)) {
                    Ok(reference) => {
                        staged.push(reference.clone());
                        host.credential_ref = Some(reference);
                    }
                    Err(error) => {
                        discard(staged);
                        return Err(format!("Could not protect the SSH password for {}: {error}", host.name));
                    }
                }
            }
            passwords.push(password);
        }
        if let Err(error) = cfg.save_to_file(&self.config_path) {
            discard(staged);
            crate::launcher_logs::record(
                crate::launcher_logs::Level::Error, crate::launcher_logs::Source::Launcher, None,
                format!("Configuration save failed: {error}"),
            );
            return Err(format!("Could not save settings: {error}"));
        }
        for (host, mut password) in cfg.ssh_hosts.iter_mut().zip(passwords) {
            host.password = std::mem::take(&mut *password);
        }
        let saved = cfg.ssh_hosts.iter().flat_map(crate::remote_desktop::credentials::references).cloned().collect();
        discard(self.saved_host_credential_refs.difference(&saved).cloned().collect());
        self.saved_host_credential_refs = saved;
        Ok(())
    }

    fn read_json<T>(path: &Path, parse: impl FnOnce(&str) -> Result<T, String>) -> Result<T, String> {
        let bytes = launcher_core::vault::read_legacy(path)?;
        parse(std::str::from_utf8(&bytes).map_err(|_| "Expected UTF-8 settings.")?)
    }

    fn document_status(result: Result<String, String>) -> (String, bool, Instant) {
        match result {
            Ok(message) => (message, false, Instant::now()),
            Err(message) => (message, true, Instant::now()),
        }
    }

    fn export_json(path: &Path, data: &impl serde::Serialize, fallback: &str) -> Result<String, String> {
        const EXISTS: &str = "That file already exists. Choose a new name for the JSON export.";
        if std::fs::symlink_metadata(path).is_ok() { return Err(EXISTS.into()); }
        if path.extension().is_some_and(|ext| {
            ["slbackup", "slvault", "slarchive"].into_iter().any(|name| ext.eq_ignore_ascii_case(name))
        }) {
            return Err("This export is readable JSON. Choose a new .json file.".into());
        }
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| "Could not stage the JSON export.")?;
        serde_json::to_writer_pretty(&mut temp, data).map_err(|_| "Could not write the JSON export.")?;
        temp.as_file().sync_all().map_err(|_| "Could not sync the JSON export.")?;
        // The preflight is for a useful message. Only this no-clobber operation closes the race.
        temp.persist_noclobber(path).map_err(|error| match error.error.kind() {
            std::io::ErrorKind::AlreadyExists => EXISTS,
            _ => "Could not publish the JSON export.",
        })?;
        Ok(path.file_name().map_or_else(|| fallback.to_owned(), |n| n.to_string_lossy().into_owned()))
    }
}

mod storage_backup { include!("storage/backup.rs"); }
mod storage_merge { include!("storage/merge.rs"); }
mod server_dialogs { include!("storage/server_dialogs.rs"); }
mod command_dialogs { include!("storage/command_dialogs.rs"); }
