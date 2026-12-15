impl LauncherApp {
    fn settings_security(&mut self, ui: &mut Ui, palette: &crate::theme::ThemePalette) {
        #[cfg(target_os = "linux")]
        if !self.settings_storage.is_legacy() {
            settings_card(ui, palette, |ui| self.cold_close_controls(ui));
            return;
        }
        settings_card(ui, palette, |ui| {
            ui.label(RichText::new("Active configuration").size(13.0).strong().color(palette.text_primary));
            ui.label("The active configuration is not encrypted by the backup feature. A startup lock is not available.");
            #[cfg(target_os = "linux")]
            self.first_protection_controls(ui);
            if ui.button("Open encrypted backups").clicked() {
                self.settings_active_tab = SettingsTab::Backup;
            }
        });
    }
}
