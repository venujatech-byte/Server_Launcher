impl LauncherApp {
    fn settings_data_backup(
        &mut self,
        ui: &mut Ui,
        palette: &crate::theme::ThemePalette,
        actions: &mut SettingsActions,
    ) {
        #[cfg(target_os = "linux")]
        if let AppSettingsStorage::Protected(protected) = &self.settings_storage {
            use launcher_core::vault::profile::ProtectedSnapshotOutcome::*;
            let available = protected.config().is_some();
            settings_card(ui, palette, |ui| {
                panel_title(ui, palette, "Automatic encrypted backups");
                if !available {
                    ui.colored_label(palette.warning, "Reopen and unlock the vault before continuing.");
                    return;
                }
                panel_help(ui, palette, "Saving keeps the previous settings, at most once every five minutes per unlock. Rotation keeps ten automatic copies and never removes manual or rollback files.");
                match protected.last_snapshot_outcome() {
                    Written => { ui.label("Previous settings backed up."); }
                    WrittenRotationIncomplete => { ui.colored_label(palette.warning, "Backup saved. Cleanup could not be verified."); }
                    Unconfirmed => { ui.colored_label(palette.warning, "Settings saved, but the automatic backup could not be verified."); }
                    NotDue => {}
                }
                panel_help(ui, palette, "To restore, exit Server Launcher. Choose Restore backup when you reopen it, then enter your vault password.");
            });
            if available {
                self.render_encrypted_backup(ui, palette, true);
            } else {
                self.backup_ui = BackupUiState::default();
            }
            return;
        }
        self.render_encrypted_backup(ui, palette, false);
        // SERVERS IMPORT / EXPORT CARD
        settings_card(ui, palette,
            |ui| {
                panel_title(ui, palette, &format!("{} Legacy JSON", crate::lucide::PACKAGE));
                panel_help(ui, palette, "JSON exports omit saved logins and extension fields. Commands and environment variables may still contain sensitive values. Import merges supported records and preferences into your current settings.");
                #[cfg(target_os = "linux")]
                panel_help(ui, palette, "To bring back settings from an older Linux installation, select its servers.json using Import legacy JSON.");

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
                        .fill(palette.bg_card)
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
