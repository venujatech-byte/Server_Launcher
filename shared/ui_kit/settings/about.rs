impl LauncherApp {
    fn settings_about(&self, ui: &mut Ui, palette: &crate::theme::ThemePalette) {
        crate::updater::render(ui, palette);
        settings_card(ui, palette, |ui| {
            panel_title(
                ui,
                palette,
                &format!("{} System diagnostics", crate::lucide::INFO),
            );
            panel_control(ui, palette, "Host LAN IP:", None, |ui| {
                ui.label(
                    RichText::new(&self.lan_ip)
                        .size(11.0)
                        .monospace()
                        .strong()
                        .color(palette.text_primary),
                );
            });
            panel_control(ui, palette, "Managed Servers:", None, |ui| {
                ui.label(
                    RichText::new(self.services.len().to_string())
                        .size(11.0)
                        .strong()
                        .color(palette.text_primary),
                );
            });
            panel_control(ui, palette, "Active Config File:", None, |ui| {
                let path = self.config_path.display().to_string();
                ui.add(
                    egui::Label::new(
                        RichText::new(&path)
                            .size(10.5)
                            .monospace()
                            .color(palette.text_secondary),
                    )
                    .truncate(),
                )
                .hover_tip(path);
            });
        });
    }
}
