impl LauncherApp {
    fn startup_settings() -> (PathBuf, ConfigFile, Option<String>) {
        let config_path = ConfigFile::default_path();
        let (config_file, config_load_error) = match ConfigFile::try_load_from_file(&config_path) {
            Ok(config) => (config, None),
            Err(error) => (ConfigFile::default(), Some(error)),
        };

        let logs_dir = config_path.parent().unwrap_or_else(|| std::path::Path::new(".")).join("logs");
        #[cfg(target_os = "linux")]
        let logs_dir = std::env::var_os("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from)
                .filter(|path| path.is_absolute()).map(|path| path.join(".local/share")))
            .map_or(logs_dir, |path| path.join("server-launcher/logs"));
        crate::launcher_logs::init(logs_dir, config_file.logs);
        crate::launcher_logs::record(
            crate::launcher_logs::Level::Info, crate::launcher_logs::Source::Launcher, None,
            "Server Launcher started",
        );
        if let Some(error) = &config_load_error {
            crate::launcher_logs::record(crate::launcher_logs::Level::Error, crate::launcher_logs::Source::Launcher, None, error);
        } else {
            crate::launcher_logs::record(crate::launcher_logs::Level::Info, crate::launcher_logs::Source::Launcher, None, "Loaded launcher configuration");
        }
        (config_path, config_file, config_load_error)
    }

    fn start_configured_services(servers: Vec<crate::config::ServerConfig>, autostart: bool) -> (Vec<Service>, bool) {
        let mut services: Vec<_> = servers.into_iter().map(Service::new).collect();
        // 🚀 Detect previously running servers and reconnect by verified process identity.
        crate::service::reconnect_services(&mut services);
        for service in &mut services {
            if service.state == ServiceState::Stopped && service.config.autostart {
                service.start();
            }
        }

        // 🚀 App autostart check and synchronization with system
        let sys_autostart = crate::autostart::is_app_autostart_enabled();
        let app_autostart = autostart || sys_autostart;
        if autostart && !sys_autostart {
            let _ = crate::autostart::set_app_autostart(true);
        }
        (services, app_autostart)
    }

    fn load_saved_passwords(ssh_hosts: &mut [SshRemoteHost]) -> Option<(String, bool, Instant)> {
        let mut credential_warning = None;
        for host in ssh_hosts {
            if host.password.is_empty() {
                if let Some(reference) = &host.credential_ref {
                    match crate::ssh_credentials::load(reference, &crate::ssh_credentials::binding(host)) {
                        Ok(password) => host.password = password,
                        Err(error) => credential_warning = Some((format!("Could not unlock the SSH credential for {}: {error}", host.name), true, Instant::now())),
                    }
                }
            }
        }
        credential_warning
    }

    fn start_configured_scripts(scripts: &[CustomScript]) -> HashMap<String, ScriptExecution> {
        let mut script_executions = HashMap::new();
        for sc in scripts {
            if sc.autostart && sc.host_id.is_none() {
                let mut exec = ScriptExecution::new(sc.id.clone());
                execute_local_script(sc, &mut exec, None);
                script_executions.insert(sc.id.clone(), exec);
            }
        }
        script_executions
    }

    fn build_config_snapshot(&self, ssh_hosts: Vec<SshRemoteHost>) -> ConfigFile {
        let package_downloads = self.remote_apps_managers.iter()
            .map(|(endpoint, state)| (endpoint.clone(), state.downloads()))
            .chain(std::iter::once(("local".into(), self.apps_manager.downloads())))
            .filter(|(_, downloads)| !downloads.is_empty())
            .collect();
        ConfigFile {
            servers: self.services.iter().map(|s| s.config.clone()).collect(),
            server_tab_order: self.server_tab_order.clone(),
            ssh_hosts,
            docker_sudo_hosts: self.docker_page.sudo_hosts().clone(),
            adb_devices: self.adb_devices.clone(),
            scripts: self.scripts.clone(),
            saved_commands: self.saved_commands.clone(),
            package_downloads,
            theme: Some(self.theme.id_str().to_string()),
            accent_color: self.custom_accent_color.clone(),
            app_autostart: self.app_autostart,
            journal_refresh_interval: Some(self.journal_refresh_interval),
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

    // Do not publish candidate values, replace credentials or release existing
    // handles before the settings file is committed.
    fn save_candidate(&mut self, cfg: &mut ConfigFile) -> Result<(), String> {
        use crate::ssh_credentials::{binding, discard, protect};
        if let Some(error) = &self.config_load_error {
            return Err(format!("{error}. Restore the settings file and restart before saving."));
        }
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
        if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("slbackup") || ext.eq_ignore_ascii_case("slvault")) {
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
