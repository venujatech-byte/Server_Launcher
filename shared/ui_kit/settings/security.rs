impl LauncherApp {
    fn settings_security(&mut self, ui: &mut Ui, palette: &crate::theme::ThemePalette, _actions: &mut SettingsActions) {
        #[cfg(target_os = "linux")]
        if !self.settings_storage.is_legacy() {
            settings_card(ui, palette, |ui| self.cold_close_controls(ui));
            return;
        }
        settings_card(ui, palette, |ui| {
            panel_title(ui, palette, "Legacy JSON profile");
            panel_help(ui, palette, "Your active settings are stored in servers.json.");
            #[cfg(target_os = "linux")]
            {
                self.first_protection_controls(ui);
                if ui.button("Choose older settings file").clicked() {
                    _actions.do_import = true;
                    self.settings_active_tab = SettingsTab::Backup;
                }
                panel_help(ui, palette, "To migrate a different file, import it first and then return here.");
            }
            if ui.button("Open encrypted backups").clicked() {
                self.settings_active_tab = SettingsTab::Backup;
            }
        });
    }
}
