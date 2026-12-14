impl LauncherApp {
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
            logs: self.log_settings.clone(),
            extra: self.config_extra.clone(),
        }
    }

    fn persist_config(&mut self) {
        self.try_persist_config();
    }

    fn try_persist_config(&mut self) -> bool {
        if let Some(error) = &self.config_load_error {
            self.import_status_msg = Some((
                format!("{error}. Restore the settings file and restart before saving."),
                true,
                Instant::now(),
            ));
            return false;
        }
        let mut ssh_hosts = self.ssh_hosts.clone();
        let mut staged_refs = Vec::new();
        for host in &mut ssh_hosts {
            if !host.password.is_empty() && host.credential_ref.is_none() {
                match crate::ssh_credentials::protect(&host.password, &crate::ssh_credentials::binding(host)) {
                    Ok(reference) => {
                        staged_refs.push(reference.clone());
                        host.credential_ref = Some(reference);
                    }
                    Err(error) => {
                        crate::ssh_credentials::discard(staged_refs);
                        self.import_status_msg = Some((format!("Could not protect the SSH password for {}: {error}", host.name), true, Instant::now()));
                        return false;
                    }
                }
            }
            host.password.clear();
        }
        let cfg = self.build_config_snapshot(ssh_hosts);
        if let Err(error) = cfg.save_to_file(&self.config_path) {
            crate::ssh_credentials::discard(staged_refs);
            crate::launcher_logs::record(
                crate::launcher_logs::Level::Error, crate::launcher_logs::Source::Launcher, None,
                format!("Configuration save failed: {error}"),
            );
            self.import_status_msg = Some((format!("Could not save settings: {error}"), true, Instant::now()));
            false
        } else {
            let saved_refs = cfg.ssh_hosts.iter().flat_map(crate::remote_desktop::credentials::references).cloned().collect();
            let removed = self.saved_host_credential_refs.difference(&saved_refs).cloned().collect();
            self.saved_host_credential_refs = saved_refs;
            crate::ssh_credentials::discard(removed);
            for (host, stored) in self.ssh_hosts.iter_mut().zip(cfg.ssh_hosts) {
                host.credential_ref = stored.credential_ref;
            }
            true
        }
    }

    pub fn import_servers_from_file_dialog(&mut self) {
        let file_opt = rfd::FileDialog::new()
            .set_title("Import servers.json Configuration")
            .add_filter("JSON Configuration (*.json)", &["json"])
            .pick_file();

        if let Some(path) = file_opt {
            match std::fs::read_to_string(&path) {
                Ok(content) => {
                    match self.import_from_json_str(&content) {
                        Ok((imported_count, updated_count)) => {
                            if !self.try_persist_config() {
                                return;
                            }
                            self.import_status_msg = Some((
                                format!("{} Imported {} new, {} updated server(s)", crate::lucide::CHECK, imported_count, updated_count),
                                false,
                                Instant::now(),
                            ));
                        }
                        Err(err) => {
                            self.import_status_msg = Some((
                                format!("Import failed: {}", err),
                                true,
                                Instant::now(),
                            ));
                        }
                    }
                }
                Err(err) => {
                    self.import_status_msg = Some((
                        format!("Failed to read file: {}", err),
                        true,
                        Instant::now(),
                    ));
                }
            }
        }
    }

    pub fn export_servers_to_file_dialog(&mut self) {
        let file_opt = rfd::FileDialog::new()
            .set_title("Export Full Backup (servers.json)")
            .set_file_name("server_launcher_backup.json")
            .add_filter("JSON Configuration (*.json)", &["json"])
            .save_file();

        if let Some(path) = file_opt {
            self.persist_config();
            let mut ssh_hosts = self.ssh_hosts.clone();
            for h in &mut ssh_hosts {
                h.password.clear();
            }
            let mut cfg = self.build_config_snapshot(ssh_hosts);
            // Legacy readable export cannot classify opaque extension data safely.
            cfg.extra = Default::default();
            cfg.remote_desktop.extra = Default::default();
            for server in &mut cfg.servers { server.extra = Default::default(); }
            match serde_json::to_string_pretty(&cfg) {
                Ok(json_str) => {
                    match std::fs::write(&path, json_str) {
                        Ok(_) => {
                            let fname = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "backup.json".to_string());
                            self.import_status_msg = Some((
                                format!(
                                    "{} Exported full backup ({} servers, {} SSH hosts, {} ADB devices, {} scripts, {} commands) to {}",
                                    crate::lucide::CHECK,
                                    cfg.servers.len(),
                                    cfg.ssh_hosts.len(),
                                    cfg.adb_devices.len(),
                                    cfg.scripts.len(),
                                    cfg.saved_commands.len(),
                                    fname
                                ),
                                false,
                                Instant::now(),
                            ));
                        }
                        Err(e) => {
                            self.import_status_msg = Some((
                                format!("Export error: {}", e),
                                true,
                                Instant::now(),
                            ));
                        }
                    }
                }
                Err(e) => {
                    self.import_status_msg = Some((
                        format!("Serialization error: {}", e),
                        true,
                        Instant::now(),
                    ));
                }
            }
        }
    }

    pub fn export_commands_to_file_dialog(&mut self, host_id: Option<&str>) {
        let file_opt = rfd::FileDialog::new()
            .set_title("Export Saved Commands")
            .set_file_name("saved_commands.json")
            .add_filter("JSON Files (*.json)", &["json"])
            .save_file();

        if let Some(path) = file_opt {
            let to_export: Vec<SavedCommand> = if let Some(hid) = host_id {
                let filtered: Vec<_> = self.saved_commands.iter().filter(|c| c.host_id.as_deref() == Some(hid)).cloned().collect();
                if filtered.is_empty() { self.saved_commands.clone() } else { filtered }
            } else {
                let filtered: Vec<_> = self.saved_commands.iter().filter(|c| c.host_id.is_none()).cloned().collect();
                if filtered.is_empty() { self.saved_commands.clone() } else { filtered }
            };

            match serde_json::to_string_pretty(&to_export) {
                Ok(json_str) => match std::fs::write(&path, json_str) {
                    Ok(_) => {
                        let fname = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "saved_commands.json".to_string());
                        self.saved_command_status_msg = Some((
                            format!("{} Exported {} command(s) to {}", crate::lucide::CHECK, to_export.len(), fname),
                            false,
                            Instant::now(),
                        ));
                    }
                    Err(e) => {
                        self.saved_command_status_msg = Some((
                            format!("Export error: {}", e),
                            true,
                            Instant::now(),
                        ));
                    }
                },
                Err(e) => {
                    self.saved_command_status_msg = Some((
                        format!("Serialization error: {}", e),
                        true,
                        Instant::now(),
                    ));
                }
            }
        }
    }

    pub fn import_commands_from_file_dialog(&mut self, host_id: Option<&str>) {
        let file_opt = rfd::FileDialog::new()
            .set_title("Import Saved Commands")
            .add_filter("JSON Files (*.json)", &["json"])
            .pick_file();

        if let Some(path) = file_opt {
            match std::fs::read_to_string(&path) {
                Ok(content) => match self.import_commands_from_json_str(&content, host_id) {
                    Ok((imported, updated)) => {
                        if !self.try_persist_config() {
                            self.saved_command_status_msg = self.import_status_msg.clone();
                            return;
                        }
                        self.saved_command_status_msg = Some((
                            format!("{} Imported {} new, {} updated command(s)", crate::lucide::CHECK, imported, updated),
                            false,
                            Instant::now(),
                        ));
                    }
                    Err(err) => {
                        self.saved_command_status_msg = Some((
                            format!("Import error: {}", err),
                            true,
                            Instant::now(),
                        ));
                    }
                },
                Err(err) => {
                    self.saved_command_status_msg = Some((
                        format!("Failed to read file: {}", err),
                        true,
                        Instant::now(),
                    ));
                }
            }
        }
    }

    pub fn import_commands_from_json_str(&mut self, content: &str, target_host: Option<&str>) -> Result<(usize, usize), String> {
        let trimmed = content.trim();
        if trimmed.is_empty() {
            return Err("File is empty".to_string());
        }

        let parsed_commands: Vec<SavedCommand> = if let Ok(cmds) = serde_json::from_str::<Vec<SavedCommand>>(trimmed) {
            cmds
        } else if let Ok(wrapper) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Some(arr) = wrapper.get("commands").or_else(|| wrapper.get("saved_commands")) {
                serde_json::from_value(arr.clone()).map_err(|e| format!("Failed to parse commands array: {}", e))?
            } else {
                return Err("Expected JSON array of commands or object with 'commands' key".to_string());
            }
        } else {
            return Err("Invalid JSON structure".to_string());
        };

        if parsed_commands.is_empty() {
            return Err("No valid commands found in file".to_string());
        }

        let mut imported_count = 0;
        let mut updated_count = 0;

        for mut cmd in parsed_commands {
            if cmd.id.trim().is_empty() {
                cmd.id = format!("cmd_{}_{}", chrono::Utc::now().timestamp_millis(), imported_count + updated_count);
            }
            if cmd.host_id.is_none() && target_host.is_some() {
                cmd.host_id = target_host.map(|s| s.to_string());
            }

            if let Some(idx) = self.saved_commands.iter().position(|c| c.id == cmd.id || (c.name == cmd.name && c.command == cmd.command && c.host_id == cmd.host_id)) {
                self.saved_commands[idx] = cmd;
                updated_count += 1;
            } else {
                self.saved_commands.push(cmd);
                imported_count += 1;
            }
        }

        if imported_count + updated_count > 0 {
            self.command_catalog_view = None;
        }
        Ok((imported_count, updated_count))
    }

    pub fn import_from_json_str(&mut self, content: &str) -> Result<(usize, usize), String> {
        let (cfg, full) = crate::config::parse_import(content)?;
        let mut imported = 0;
        let mut updated = 0;
        for server in cfg.servers {
            if let Some(current) = self.services.iter_mut().find(|s| s.config.key == server.key) {
                current.config = server;
                updated += 1;
            } else {
                self.services.push(Service::new(server));
                imported += 1;
            }
        }
        if full {
            for key in cfg.server_tab_order {
                if !self.server_tab_order.contains(&key) {
                    self.server_tab_order.push(key);
                }
            }
            for mut host in cfg.ssh_hosts {
                if let Some(current) = self.ssh_hosts.iter_mut().find(|h| h.id == host.id) {
                    if host.credential_ref.is_none() && host.password.is_empty()
                        && crate::ssh_credentials::binding(current) == crate::ssh_credentials::binding(&host) {
                        host.credential_ref.clone_from(&current.credential_ref);
                    }
                    *current = host;
                    updated += 1;
                } else {
                    self.ssh_hosts.push(host);
                    imported += 1;
                }
            }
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
            if !cfg.saved_commands.is_empty() {
                self.command_catalog_view = None;
            }
            for (new, changed) in [
                merge(&mut self.adb_devices, cfg.adb_devices, |v| &v.id),
                merge(&mut self.scripts, cfg.scripts, |v| &v.id),
                merge(&mut self.saved_commands, cfg.saved_commands, |v| &v.id),
            ] {
                imported += new;
                updated += changed;
            }
            if let Some(id) = cfg.theme {
                self.theme = ThemeMode::from_id_str(&id);
            }
            if let Some(hex) = cfg.accent_color {
                self.settings_custom_hex_input = hex.clone();
                self.custom_accent_color = Some(hex);
            }
            self.app_autostart = cfg.app_autostart;
            if let Some(interval) = cfg.journal_refresh_interval {
                self.journal_refresh_interval = interval;
            }
            self.ssh_idle = cfg.ssh_idle;
            self.ssh_probe_timeouts = cfg.ssh_probe_timeouts;
        }
        Ok((imported, updated))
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
        use launcher_core::vault::{read_legacy, Vault};
        let encrypted = !path.extension().is_some_and(|s| s.eq_ignore_ascii_case("json"));
        let cfg = if encrypted {
            let data = Vault::open(path)?.unlock(password)?.read()?;
            let backup: PortableBackup = serde_json::from_slice(&data).map_err(|_| "Invalid backup data.")?;
            backup.validate()?;
            backup.config
        } else {
            let bytes = read_legacy(path)?;
            crate::config::parse_import(std::str::from_utf8(&bytes).map_err(|_| "Expected UTF-8 settings.")?)?.0
        };
        Ok(BackupPreview {
            servers: cfg.servers.len(),
            ssh_hosts: cfg.ssh_hosts.len(),
            adb_devices: cfg.adb_devices.len(),
            scripts: cfg.scripts.len(),
            saved_commands: cfg.saved_commands.len(),
            autostart_items: cfg.servers.iter().filter(|s| s.autostart).count()
                + cfg.scripts.iter().filter(|s| s.autostart).count(),
            encrypted,
        })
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
