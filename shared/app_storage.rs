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
            let cfg = self.build_config_snapshot(ssh_hosts);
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
        let trimmed = content.trim();
        if trimmed.is_empty() {
            return Err("File is empty".to_string());
        }

        let mut imported = 0;
        let mut updated = 0;

        fn add_server(
            srv_cfg: ServerConfig,
            services: &mut Vec<Service>,
            imported: &mut usize,
            updated: &mut usize,
        ) {
            let key = if srv_cfg.key.trim().is_empty() {
                srv_cfg.name.to_lowercase().replace(' ', "_")
            } else {
                srv_cfg.key.clone()
            };
            let mut final_cfg = srv_cfg;
            final_cfg.key = key;

            if let Some(existing) = services.iter_mut().find(|s| s.config.key == final_cfg.key) {
                existing.config = final_cfg;
                *updated += 1;
            } else {
                services.push(Service::new(final_cfg));
                *imported += 1;
            }
        }

        // 1. Try parsing full ConfigFile (when JSON object contains ConfigFile keys)
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Some(obj) = val.as_object() {
                let is_full_config = [
                    "ssh_hosts",
                    "adb_devices",
                    "scripts",
                    "saved_commands",
                    "server_tab_order",
                    "theme",
                    "accent_color",
                    "ssh_idle",
                    "ssh_probe_timeouts",
                ]
                .iter()
                .any(|k| obj.contains_key(*k));

                if is_full_config {
                    if let Ok(cfg) = serde_json::from_value::<ConfigFile>(val.clone()) {
                        for s in cfg.servers {
                            add_server(s, &mut self.services, &mut imported, &mut updated);
                        }
                        for key in cfg.server_tab_order {
                            if !self.server_tab_order.contains(&key) {
                                self.server_tab_order.push(key);
                            }
                        }
                        for h in cfg.ssh_hosts {
                            if let Some(existing) = self.ssh_hosts.iter_mut().find(|e| e.id == h.id) {
                                let kept_ref = existing.credential_ref.clone();
                                *existing = h;
                                if existing.credential_ref.is_none() {
                                    existing.credential_ref = kept_ref;
                                }
                                updated += 1;
                            } else {
                                self.ssh_hosts.push(h);
                                imported += 1;
                            }
                        }
                        for dev in cfg.adb_devices {
                            if let Some(existing) = self.adb_devices.iter_mut().find(|e| e.id == dev.id) {
                                *existing = dev;
                                updated += 1;
                            } else {
                                self.adb_devices.push(dev);
                                imported += 1;
                            }
                        }
                        for sc in cfg.scripts {
                            if let Some(existing) = self.scripts.iter_mut().find(|e| e.id == sc.id) {
                                *existing = sc;
                                updated += 1;
                            } else {
                                self.scripts.push(sc);
                                imported += 1;
                            }
                        }
                        for cmd in cfg.saved_commands {
                            if let Some(existing) = self.saved_commands.iter_mut().find(|e| e.id == cmd.id) {
                                *existing = cmd;
                                updated += 1;
                            } else {
                                self.saved_commands.push(cmd);
                                imported += 1;
                            }
                            self.command_catalog_view = None;
                        }
                        if let Some(theme_id) = cfg.theme {
                            self.theme = ThemeMode::from_id_str(&theme_id);
                        }
                        if cfg.accent_color.is_some() {
                            self.custom_accent_color = cfg.accent_color.clone();
                            if let Some(ref hex) = self.custom_accent_color {
                                self.settings_custom_hex_input = hex.clone();
                            }
                        }
                        self.app_autostart = cfg.app_autostart;
                        if let Some(interval) = cfg.journal_refresh_interval {
                            self.journal_refresh_interval = interval;
                        }
                        self.ssh_idle = cfg.ssh_idle;
                        self.ssh_probe_timeouts = cfg.ssh_probe_timeouts;
                        return Ok((imported, updated));
                    }
                }
            }
        }

        // 2. Try parsing as Vec<ServerConfig> array
        if let Ok(servers) = serde_json::from_str::<Vec<ServerConfig>>(trimmed) {
            if !servers.is_empty() {
                for s in servers {
                    add_server(s, &mut self.services, &mut imported, &mut updated);
                }
                return Ok((imported, updated));
            }
        }

        // 3. Try parsing generic JSON object with a "servers" or "mcpServers" field, or direct map
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Some(servers_val) = val.get("servers") {
                if let Ok(servers) = serde_json::from_value::<Vec<ServerConfig>>(servers_val.clone()) {
                    if !servers.is_empty() {
                        for s in servers {
                            add_server(s, &mut self.services, &mut imported, &mut updated);
                        }
                        return Ok((imported, updated));
                    }
                } else if let Some(map) = servers_val.as_object() {
                    for (key, srv_val) in map {
                        if let Some(srv_cfg) = crate::config::parse_server_json_value(key, srv_val) {
                            add_server(srv_cfg, &mut self.services, &mut imported, &mut updated);
                        }
                    }
                    if imported > 0 || updated > 0 {
                        return Ok((imported, updated));
                    }
                }
            }

            // MCP servers format (Claude Desktop / Gemini CLI / Cursor configs)
            if let Some(mcp_map) = val.get("mcpServers").and_then(|v| v.as_object()) {
                for (key, srv_val) in mcp_map {
                    if let Some(srv_cfg) = crate::config::parse_server_json_value(key, srv_val) {
                        add_server(srv_cfg, &mut self.services, &mut imported, &mut updated);
                    }
                }
                if imported > 0 || updated > 0 {
                    return Ok((imported, updated));
                }
            }

            // Dictionary format: { "stitch": { "type": "http", ... } }
            if let Some(map) = val.as_object() {
                let mut map_imported = false;
                for (key, srv_val) in map {
                    if let Some(srv_cfg) = crate::config::parse_server_json_value(key, srv_val) {
                        add_server(srv_cfg, &mut self.services, &mut imported, &mut updated);
                        map_imported = true;
                    }
                }
                if map_imported && (imported > 0 || updated > 0) {
                    return Ok((imported, updated));
                }
            }

            // Single server object
            if let Some(single) = crate::config::parse_server_json_value("imported", &val) {
                add_server(single, &mut self.services, &mut imported, &mut updated);
                return Ok((imported, updated));
            }
        }

        Err("Invalid servers JSON format. Expected a configuration containing a 'servers' list or an array of server objects.".to_string())
    }
}
