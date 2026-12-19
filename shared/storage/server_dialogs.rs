use super::*;

impl LauncherApp {
    pub fn import_servers_from_file_dialog(&mut self) {
        if !self.legacy_settings_action_allowed() {
            return;
        }
        let Some(path) = crate::file_picker::FileDialog::new()
            .set_title("Import servers.json Configuration")
            .add_filter("JSON Configuration (*.json)", &["json"])
            .pick_file() else { return; };
        let result = Self::read_json(&path, crate::config::parse_import).and_then(|(cfg, full)| {
            let preview = storage_backup::BackupPreview::new(&cfg, false);
            let description = format!(
                "{} servers, {} SSH hosts, {} ADB devices, {} scripts, {} saved commands, {} autostart items.\n\nMatching IDs will be updated. Docker sudo preferences, package history, and global Remote Desktop and log settings will be kept from this profile. Import only trusted settings. Imported commands can run at the next startup.",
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
        if self.config_load_error.is_some() {
            self.import_status_msg = Some(Self::document_status(Err(
                "Resolve the settings load error before exporting.".into(),
            )));
            return;
        }
        let Some(path) = crate::file_picker::FileDialog::new()
            .set_title("Export Legacy JSON")
            .set_file_name("server_launcher_backup.json")
            .add_filter("JSON Configuration (*.json)", &["json"])
            .save_file() else { return; };
        let mut cfg = self.build_config_snapshot(self.ssh_hosts.clone());
        for host in &mut cfg.ssh_hosts {
            host.password.clear();
            host.credential_ref = None;
            if let Some(profile) = &mut host.rdp { profile.credential_ref = None; }
            if let Some(profile) = &mut host.vnc { profile.credential_ref = None; }
        }
        // Legacy readable export cannot classify opaque extension data safely.
        cfg.extra = Default::default();
        cfg.remote_desktop.extra = Default::default();
        for server in &mut cfg.servers { server.extra = Default::default(); }
        let result = Self::export_json(&path, &cfg, "backup.json").map(|name| format!(
            "{} Exported JSON ({} servers, {} SSH hosts, {} ADB devices, {} scripts, {} commands) to {}. Saved logins were excluded.",
            crate::lucide::CHECK, cfg.servers.len(), cfg.ssh_hosts.len(), cfg.adb_devices.len(),
            cfg.scripts.len(), cfg.saved_commands.len(), name
        ));
        self.import_status_msg = Some(Self::document_status(result));
    }
}
