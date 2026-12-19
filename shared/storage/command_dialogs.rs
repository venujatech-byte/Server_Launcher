use super::*;

impl LauncherApp {
    pub fn export_commands_to_file_dialog(&mut self, host_id: Option<&str>) {
        if let Err(error) = self.require_legacy_settings_access() {
            self.saved_command_status_msg = Some(Self::document_status(Err(error)));
            return;
        }
        let Some(path) = crate::file_picker::FileDialog::new()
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
        if let Err(error) = self.require_legacy_settings_access() {
            self.saved_command_status_msg = Some(Self::document_status(Err(error)));
            return;
        }
        let Some(path) = crate::file_picker::FileDialog::new()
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
}
