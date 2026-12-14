impl LauncherApp {
    fn settings_about(&self, ui: &mut Ui, palette: &crate::theme::ThemePalette) {
        crate::updater::render(ui, palette);
        // DIAGNOSTICS & SYSTEM INFO
        settings_card(ui, palette,
            |ui| {
                ui.label(RichText::new(format!("{} System Diagnostics", crate::lucide::INFO)).size(13.0).strong().color(palette.text_primary));
                ui.add_space(10.0);

                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Host LAN IP:").size(11.0).color(palette.text_muted));
                    ui.label(RichText::new(&self.lan_ip).size(11.0).monospace().strong().color(palette.text_primary));
                    ui.add_space(12.0);
                    ui.label(RichText::new("Managed Servers:").size(11.0).color(palette.text_muted));
                    ui.label(RichText::new(format!("{}", self.services.len())).size(11.0).strong().color(palette.text_primary));
                });

                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Active Config File:").size(11.0).color(palette.text_muted));
                    ui.add(egui::Label::new(RichText::new(self.config_path.display().to_string()).size(10.5).monospace().color(palette.text_secondary)).truncate()).hover_tip(self.config_path.display().to_string());
                });
            });
    }
}
