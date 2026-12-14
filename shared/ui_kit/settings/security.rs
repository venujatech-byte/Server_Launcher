impl LauncherApp {
    fn settings_security(&mut self, ui: &mut Ui, palette: &crate::theme::ThemePalette) {
        settings_card(ui, palette, |ui| {
            ui.label(RichText::new("Active configuration").size(13.0).strong().color(palette.text_primary));
            ui.label("The active configuration is not encrypted by the backup feature. A startup lock is not available.");
            if ui.button("Open encrypted backups").clicked() {
                self.settings_active_tab = SettingsTab::Backup;
            }
        });
    }
}
