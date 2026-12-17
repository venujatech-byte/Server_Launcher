use super::*;

impl LauncherApp {
    pub fn import_servers_from_file_dialog(&mut self) {
        if !self.legacy_settings_action_allowed() {
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import servers.json Configuration")
            .add_filter("JSON Configuration (*.json)", &["json"])
            .pick_file() else { return; };
        let result = Self::read_json(&path, crate::config::parse_import).and_then(|(cfg, full)| {
            let preview = storage_backup::BackupPreview::new(&cfg, false);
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
        if !self.legacy_settings_action_allowed() {
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export Full Backup (servers.json)")
            .set_file_name("server_launcher_backup.json")
            .add_filter("JSON Configuration (*.json)", &["json"])
            .save_file() else { return; };
        if !self.try_persist_config() { return; }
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
}
