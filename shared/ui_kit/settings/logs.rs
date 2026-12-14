impl LauncherApp {
    fn settings_logs(&mut self, ui: &mut Ui, palette: &crate::theme::ThemePalette) {
        let previous = self.log_settings.clone();
        settings_card(ui, palette,
            |ui| {
                ui.label(RichText::new(format!("{} Log storage", SettingsTab::Logs.icon()))
                    .size(13.0).strong().color(palette.text_primary));
                ui.checkbox(&mut self.log_settings.save_to_file, "Save logs to file");
                if !self.log_settings.save_to_file {
                    ui.label(RichText::new("New logs are kept until the app closes.").color(palette.text_muted));
                }
                ui.add_enabled_ui(self.log_settings.save_to_file, |ui| {
                    egui::Grid::new("settings_log_limits")
                        .spacing([14.0, 5.0])
                        .show(ui, |ui| {
                            ui.label("Max file size");
                            ui.add(egui::DragValue::new(&mut self.log_settings.max_file_mb)
                                .range(1..=100).suffix(" MB"));
                            ui.end_row();

                            ui.label("Files to keep");
                            ui.add(egui::DragValue::new(&mut self.log_settings.files_to_keep)
                                .range(1..=20));
                            ui.end_row();

                            ui.label("Minimum level to save");
                            egui::ComboBox::from_id_salt("logs_min_level")
                                .selected_text(self.log_settings.min_level.label())
                                .show_ui(ui, |ui| {
                                    for level in crate::launcher_logs::Level::ALL {
                                        ui.selectable_value(&mut self.log_settings.min_level, level, level.label());
                                    }
                                });
                            ui.end_row();
                        });
                    crate::launcher_logs_view::persistence_filters(ui, &mut self.log_settings);
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Open logs folder").clicked() {
                        if let Some(folder) = crate::launcher_logs::folder() {
                            std::thread::spawn(move || {
                                #[cfg(windows)]
                                let program = "explorer.exe";
                                #[cfg(target_os = "macos")]
                                let program = "open";
                                #[cfg(not(any(windows, target_os = "macos")))]
                                let program = "xdg-open";
                                let result = std::fs::create_dir_all(&folder).and_then(|_| {
                                    std::process::Command::new(program).arg(folder).spawn()
                                });
                                if let Err(error) = result {
                                    crate::launcher_logs::record(
                                        crate::launcher_logs::Level::Warn,
                                        crate::launcher_logs::Source::System,
                                        None,
                                        format!("Could not open logs folder: {error}"),
                                    );
                                }
                            });
                        }
                    }
                    delete_logs_popup(ui, palette);
                });
                if let Some(warning) = crate::launcher_logs::warning() {
                    ui.label(RichText::new(warning).color(palette.warning));
                }
            });
        if previous != self.log_settings {
            crate::launcher_logs::configure(self.log_settings.clone());
            self.persist_config();
        }
    }
}
