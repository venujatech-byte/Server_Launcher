impl LauncherApp {
    fn settings_data_backup(
        &mut self,
        ui: &mut Ui,
        palette: &crate::theme::ThemePalette,
        actions: &mut SettingsActions,
    ) {
        self.render_encrypted_backup(ui, palette);
        // SERVERS IMPORT / EXPORT CARD
        settings_card(ui, palette,
            |ui| {
                ui.label(RichText::new(format!("{} Configuration Data & Backups", crate::lucide::PACKAGE)).size(13.0).strong().color(palette.text_primary));
                ui.add_space(4.0);
                ui.label(RichText::new("Legacy JSON. This format is readable and may contain sensitive values in commands or environment variables. Prefer an encrypted backup when sharing or archiving.").size(11.0).color(palette.text_muted));
                ui.add_space(14.0);

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;

                    let btn_import = egui::Button::new(RichText::new(format!("{} Import legacy JSON", crate::lucide::DOWNLOAD)).size(11.5).strong().color(palette.accent_text))
                        .fill(palette.accent)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(999.0))
                        .min_size(egui::vec2(160.0, 32.0));
                    if ui.add(btn_import).hover_tip("Select and import a backup or servers.json file").clicked() {
                        actions.do_import = true;
                    }

                    let btn_export = egui::Button::new(RichText::new(format!("{} Export legacy JSON", crate::lucide::UPLOAD)).size(11.5).strong().color(palette.text_primary))
                        .fill(palette.bg_button)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(999.0))
                        .min_size(egui::vec2(160.0, 32.0));
                    if ui.add(btn_export).hover_tip("Export all servers, SSH hosts, ADB devices, scripts, commands, and settings").clicked() {
                        actions.do_export = true;
                    }
                });

                if let Some((ref msg, is_err, _)) = self.import_status_msg {
                    ui.add_space(10.0);
                    let color = if is_err { palette.danger } else { palette.success };
                    Frame::none()
                        .fill(palette.bg_subtle)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(6.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(msg).size(11.0).color(color));
                        });
                }
            });
    }
}
