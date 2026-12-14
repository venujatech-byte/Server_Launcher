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
        let text = serde_json::to_string_pretty(data).map_err(|e| format!("Serialization error: {e}"))?;
        std::fs::write(path, text).map_err(|e| format!("Export error: {e}"))?;
        Ok(path.file_name().map_or_else(|| fallback.to_owned(), |n| n.to_string_lossy().into_owned()))
    }

    pub fn import_servers_from_file_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import servers.json Configuration")
            .add_filter("JSON Configuration (*.json)", &["json"])
            .pick_file() else { return; };
        let result = Self::read_json(&path, crate::config::parse_import).and_then(|(cfg, full)| {
            let preview = BackupPreview::new(&cfg, false);
            let description = format!(
                "{} servers, {} SSH hosts, {} ADB devices, {} scripts, {} saved commands, {} autostart items.\n\nMatching IDs will be updated. Only merge trusted settings: commands may run at next startup.",
                preview.servers, preview.ssh_hosts, preview.adb_devices, preview.scripts,
                preview.saved_commands, preview.autostart_items,
            );
            if rfd::MessageDialog::new().set_title("Merge settings?")
                .set_description(description).set_buttons(rfd::MessageButtons::YesNo).show() != rfd::MessageDialogResult::Yes {
                return Ok(None);
            }
            self.merge_config(cfg, full).map(Some)
        }).transpose();
        let Some(result) = result else { return; };
        self.import_status_msg = Some(Self::document_status(result.map(|(new, changed)|
            format!("{} Imported {new} new, {changed} updated record(s)", crate::lucide::CHECK)
        )));
    }

    pub fn export_servers_to_file_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export Full Backup (servers.json)")
            .set_file_name("server_launcher_backup.json")
            .add_filter("JSON Configuration (*.json)", &["json"])
            .save_file() else { return; };
        self.persist_config();
        let mut cfg = self.build_config_snapshot(self.ssh_hosts.clone());
        for host in &mut cfg.ssh_hosts { host.password.clear(); }
        // Legacy readable export cannot classify opaque extension data safely.
        cfg.extra = Default::default();
        cfg.remote_desktop.extra = Default::default();
        for server in &mut cfg.servers { server.extra = Default::default(); }
        let result = Self::export_json(&path, &cfg, "backup.json").map(|name| format!(
            "{} Exported full backup ({} servers, {} SSH hosts, {} ADB devices, {} scripts, {} commands) to {}",
            crate::lucide::CHECK, cfg.servers.len(), cfg.ssh_hosts.len(), cfg.adb_devices.len(),
            cfg.scripts.len(), cfg.saved_commands.len(), name
        ));
        self.import_status_msg = Some(Self::document_status(result));
    }

    pub fn export_commands_to_file_dialog(&mut self, host_id: Option<&str>) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export Saved Commands")
            .set_file_name("saved_commands.json")
            .add_filter("JSON Files (*.json)", &["json"])
            .save_file() else { return; };
        let mut selected: Vec<_> = self.saved_commands.iter()
            .filter(|c| c.host_id.as_deref() == host_id).collect();
        if selected.is_empty() { selected.extend(&self.saved_commands); }
        let result = Self::export_json(&path, &selected, "saved_commands.json")
            .map(|name| format!("{} Exported {} command(s) to {name}", crate::lucide::CHECK, selected.len()));
        self.saved_command_status_msg = Some(Self::document_status(result));
    }

    pub fn import_commands_from_file_dialog(&mut self, host_id: Option<&str>) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import Saved Commands")
            .add_filter("JSON Files (*.json)", &["json"])
            .pick_file() else { return; };
        let result = Self::read_json(&path, |s| self.import_commands_from_json_str(s, host_id));
        self.saved_command_status_msg = Some(Self::document_status(result.map(|(new, changed)|
            format!("{} Imported {new} new, {changed} updated command(s)", crate::lucide::CHECK)
        )));
    }

    pub fn import_commands_from_json_str(&mut self, content: &str, target_host: Option<&str>) -> Result<(usize, usize), String> {
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Commands {
            Array(Vec<SavedCommand>),
            Wrapped { #[serde(alias = "saved_commands")] commands: Vec<SavedCommand> },
        }
        let (Commands::Array(parsed) | Commands::Wrapped { commands: parsed }) =
            serde_json::from_str(content).map_err(|_| "Expected a command array or a commands wrapper.")?;
        if parsed.is_empty() { return Err("No valid commands found in file".into()); }
        let mut cfg = self.build_config_snapshot(self.ssh_hosts.clone());
        let mut seen = std::collections::HashSet::new();
        let mut imported_count = 0;
        let mut updated_count = 0;

        for mut cmd in parsed {
            if cmd.id.trim().is_empty() {
                cmd.id = format!("cmd_{}_{}", chrono::Utc::now().timestamp_millis(), imported_count + updated_count);
            }
            if !seen.insert(cmd.id.clone()) { return Err("Duplicate saved command ID.".into()); }
            if cmd.host_id.is_none() && target_host.is_some() {
                cmd.host_id = target_host.map(|s| s.to_string());
            }

            if let Some(idx) = cfg.saved_commands.iter().position(|c| c.id == cmd.id || (c.name == cmd.name && c.command == cmd.command && c.host_id == cmd.host_id)) {
                cfg.saved_commands[idx] = cmd;
                updated_count += 1;
            } else {
                cfg.saved_commands.push(cmd);
                imported_count += 1;
            }
        }

        self.save_candidate(&mut cfg)?;
        self.saved_commands = cfg.saved_commands;
        self.ssh_hosts = cfg.ssh_hosts;
        self.command_catalog_view = None;
        Ok((imported_count, updated_count))
    }

    fn merge_config(&mut self, mut incoming: ConfigFile, full: bool) -> Result<(usize, usize), String> {
        use crate::remote_desktop::credentials::{load, DesktopProtocol};
        use crate::ssh_credentials::binding;

        let busy = "Stop affected services and scripts, close device sessions and restart before merging a previously used host.";
        if self.services.iter().any(|s| (s.is_active() || s.state == ServiceState::Stopping || s.restart_at.is_some())
            && incoming.servers.iter().any(|v| s.config.key == v.key))
            || incoming.scripts.iter().any(|s| self.script_executions.get(&s.id)
                .is_some_and(|e| e.status.try_lock().map_or(true, |v| *v == ScriptRunStatus::Running)))
            || (!incoming.adb_devices.is_empty() && (self.adb_mirror_active || !self.adb_scrcpy_children.is_empty()
                || !self.adb_tauri_opened.is_empty())) {
            return Err(busy.into());
        }

        let mut changed_hosts = Vec::new();
        for host in &mut incoming.ssh_hosts {
            let current = self.ssh_hosts.iter().find(|v| v.id == host.id);
            if !host.password.is_empty() {
                // An explicitly supplied password always needs its own fresh binding.
                host.credential_ref = None;
            } else if let Some(existing) = current.filter(|v| binding(v) == binding(host)
                && (host.credential_ref.is_none() || host.credential_ref == v.credential_ref)) {
                host.credential_ref.clone_from(&existing.credential_ref);
                host.password.clone_from(&existing.password);
            } else if let Some(reference) = &host.credential_ref {
                host.password = crate::ssh_credentials::load(reference, &binding(host))?;
            }
            if let Some(existing) = current.filter(|v| binding(v) == binding(host)) {
                // Older files can omit desktop profiles. Merge never erases them by omission.
                if host.rdp.is_none() { host.rdp.clone_from(&existing.rdp); }
                if host.vnc.is_none() { host.vnc.clone_from(&existing.vnc); }
            }
            if current == Some(&*host) { continue; }
            if current.is_some() {
                if self.selected_machine == host.id || self.remote_terminals.contains_key(&host.id)
                    || self.desktop_sessions.open_count(&host.id) > 0
                    || self.remote_host_lifetimes.try_lock().map_or(true, |m| m.contains_key(&host.id))
                    || self.remote_command_activity.try_lock().map_or(true, |m| m.get(&host.id).is_some_and(|a| a.count > 0)) {
                    return Err(busy.into());
                }
                changed_hosts.push(host.id.clone());
            }
            // An unavailable reference must not replace a usable desktop password.
            for protocol in DesktopProtocol::ALL { load(host, protocol)?; }
        }

        let mut cfg = self.build_config_snapshot(self.ssh_hosts.clone());
        fn merge<T>(current: &mut Vec<T>, incoming: Vec<T>, id: fn(&T) -> &str) -> (usize, usize) {
            let total = incoming.len();
            let before = current.len();
            for item in incoming {
                if let Some(entry) = current.iter_mut().find(|e| id(e) == id(&item)) {
                    *entry = item;
                } else {
                    current.push(item);
                }
            }
            let added = current.len() - before;
            (added, total - added)
        }
        let (mut added, mut updated) = merge(&mut cfg.servers, incoming.servers, |v| &v.key);
        if full {
            for key in incoming.server_tab_order {
                if !cfg.server_tab_order.contains(&key) { cfg.server_tab_order.push(key); }
            }
            for (new, changed) in [
                merge(&mut cfg.ssh_hosts, incoming.ssh_hosts, |v| &v.id),
                merge(&mut cfg.adb_devices, incoming.adb_devices, |v| &v.id),
                merge(&mut cfg.scripts, incoming.scripts, |v| &v.id),
                merge(&mut cfg.saved_commands, incoming.saved_commands, |v| &v.id),
            ] {
                added += new;
                updated += changed;
            }
            cfg.theme = incoming.theme.or(cfg.theme);
            cfg.accent_color = incoming.accent_color.or(cfg.accent_color);
            cfg.app_autostart = incoming.app_autostart;
            cfg.journal_refresh_interval = incoming.journal_refresh_interval.or(cfg.journal_refresh_interval);
            cfg.ssh_idle = incoming.ssh_idle;
            cfg.ssh_probe_timeouts = incoming.ssh_probe_timeouts;
        }

        self.save_candidate(&mut cfg)?;
        // The merge updates in place, then appends new keys; keep process handles.
        let mut servers = cfg.servers.into_iter();
        for (service, config) in self.services.iter_mut().zip(&mut servers) { service.config = config; }
        self.services.extend(servers.map(Service::new));
        self.ssh_hosts = cfg.ssh_hosts;
        for id in changed_hosts { self.invalidate_remote_host(&id); }
        if full {
            self.server_tab_order = cfg.server_tab_order;
            self.adb_devices = cfg.adb_devices;
            self.scripts = cfg.scripts;
            self.saved_commands = cfg.saved_commands;
            self.command_catalog_view = None;
            if let Some(id) = cfg.theme { self.theme = ThemeMode::from_id_str(&id); }
            if let Some(hex) = cfg.accent_color {
                self.settings_custom_hex_input = hex.clone();
                self.custom_accent_color = Some(hex);
            }
            self.app_autostart = cfg.app_autostart;
            if let Some(interval) = cfg.journal_refresh_interval { self.journal_refresh_interval = interval; }
            self.ssh_idle = cfg.ssh_idle;
            self.ssh_probe_timeouts = cfg.ssh_probe_timeouts;
        }
        Ok((added, updated))
    }
}

/// A preview contains counts only. Never retain a decrypted backup in egui state.
pub(crate) struct BackupPreview {
    pub servers: usize,
    pub ssh_hosts: usize,
    pub adb_devices: usize,
    pub scripts: usize,
    pub saved_commands: usize,
    pub autostart_items: usize,
    pub encrypted: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PortableBackup {
    backup_version: u8,
    config: ConfigFile,
    credentials: BTreeMap<String, BackupSecrets>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BackupSecrets {
    ssh: String,
    rdp: String,
    vnc: String,
}

impl Drop for BackupSecrets {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.ssh.zeroize();
        self.rdp.zeroize();
        self.vnc.zeroize();
    }
}

impl PortableBackup {
    fn capture(mut config: ConfigFile) -> Result<Self, String> {
        use crate::remote_desktop::credentials::{load, DesktopProtocol};
        let mut credentials = BTreeMap::new();
        for host in &mut config.ssh_hosts {
            // Never export a reference to another machine's OS credential store.
            let mut secrets = BackupSecrets { ssh: std::mem::take(&mut host.password), rdp: String::new(), vnc: String::new() };
            if let Some(reference) = host.credential_ref.take() {
                if secrets.ssh.is_empty() {
                    secrets.ssh = crate::ssh_credentials::load(&reference, &crate::ssh_credentials::binding(host))?;
                }
            }
            for (protocol, field) in [(DesktopProtocol::Rdp, &mut secrets.rdp), (DesktopProtocol::Vnc, &mut secrets.vnc)] {
                if let Some(mut value) = load(host, protocol)? {
                    *field = std::mem::take(&mut *value);
                }
            }
            if let Some(p) = &mut host.rdp { p.credential_ref = None; }
            if let Some(p) = &mut host.vnc { p.credential_ref = None; }
            credentials.insert(host.id.clone(), secrets);
        }
        let backup = Self { backup_version: 1, config, credentials };
        backup.validate()?;
        Ok(backup)
    }

    fn validate(&self) -> Result<(), String> {
        crate::config::validate_ids(&self.config)?;
        if self.backup_version != 1 || self.credentials.len() != self.config.ssh_hosts.len() {
            return Err("Unrecognized or incomplete backup.".into());
        }
        for host in &self.config.ssh_hosts {
            let secrets = self.credentials.get(&host.id).ok_or("Missing backup entry.")?;
            if !host.password.is_empty() || crate::remote_desktop::credentials::references(host).next().is_some()
                || (host.rdp.is_none() && !secrets.rdp.is_empty())
                || (host.vnc.is_none() && !secrets.vnc.is_empty()) {
                return Err("Invalid backup credential mapping.".into());
            }
        }
        Ok(())
    }
}

impl LauncherApp {
    pub fn export_encrypted_backup(&self, path: &Path, password: &str) -> Result<(), String> {
        if self.config_load_error.is_some() {
            return Err("Resolve settings errors before exporting a full backup.".into());
        }
        if !path.extension().is_some_and(|s| s.eq_ignore_ascii_case("slbackup")) {
            return Err("Use a new .slbackup file.".into());
        }
        if password.trim().is_empty() { return Err("Enter a backup passphrase.".into()); }
        let backup = PortableBackup::capture(self.build_config_snapshot(self.ssh_hosts.clone()))?;
        let data = zeroize::Zeroizing::new(serde_json::to_vec(&backup).map_err(|_| "Cannot serialize backup.")?);
        launcher_core::vault::Vault::create(path, password, &data)?;
        if launcher_core::vault::Vault::open(path)?.unlock(password)?.read()? != data {
            return Err("Written backup did not match the requested data.".into());
        }
        Ok(())
    }

    pub fn preview_backup(&self, path: &Path, password: &str) -> Result<BackupPreview, String> {
        use launcher_core::vault::Vault;
        let encrypted = !path.extension().is_some_and(|s| s.eq_ignore_ascii_case("json"));
        let cfg = if encrypted {
            let data = Vault::open(path)?.unlock(password)?.read()?;
            let backup: PortableBackup = serde_json::from_slice(&data).map_err(|_| "Invalid backup data.")?;
            backup.validate()?;
            backup.config
        } else {
            Self::read_json(path, crate::config::parse_import)?.0
        };
        Ok(BackupPreview::new(&cfg, encrypted))
    }
}

impl BackupPreview {
    fn new(cfg: &ConfigFile, encrypted: bool) -> Self {
        Self {
            servers: cfg.servers.len(),
            ssh_hosts: cfg.ssh_hosts.len(),
            adb_devices: cfg.adb_devices.len(),
            scripts: cfg.scripts.len(),
            saved_commands: cfg.saved_commands.len(),
            autostart_items: cfg.servers.iter().filter(|s| s.autostart).count()
                + cfg.scripts.iter().filter(|s| s.autostart).count(),
            encrypted,
        }
    }
}

#[cfg(test)]
mod backup_tests {
    use super::*;

    #[test]
    fn portable_backup_separates_secrets_and_rejects_missing_mappings() {
        let cfg: ConfigFile = serde_json::from_str(r#"{
            "servers":[{"key":"a","name":"A","command":"example","env":{"API":"test"},"headers":{"Token":"test"}}],
            "ssh_hosts":[{"id":"h","name":"Example","host":"example.invalid","password":"fixture"}]
        }"#).unwrap();
        let mut backup = PortableBackup::capture(cfg).unwrap();
        assert!(backup.config.ssh_hosts[0].password.is_empty());
        assert_eq!(backup.credentials["h"].ssh, "fixture");
        assert_eq!(backup.config.servers[0].headers["Token"], "test");
        backup.credentials.clear();
        assert!(backup.validate().is_err());
    }
}
