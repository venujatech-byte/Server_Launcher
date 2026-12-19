impl LauncherApp {
    fn settings_logs(&mut self, ui: &mut Ui, palette: &crate::theme::ThemePalette) {
        let previous = self.log_settings.clone();
        settings_card(ui, palette, |ui| {
            panel_title(
                ui,
                palette,
                &format!("{} Log storage", SettingsTab::Logs.icon()),
            );
            kit::switch(ui, &mut self.log_settings.save_to_file, "Save logs to file", None, palette);
            if !self.log_settings.save_to_file {
                panel_help(ui, palette, "New logs are kept until the app closes.");
            }
            ui.add_enabled_ui(self.log_settings.save_to_file, |ui| {
                panel_control(ui, palette, "Max file size", None, |ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.log_settings.max_file_mb)
                            .range(1..=100)
                            .suffix(" MB"),
                    );
                });
                panel_control(ui, palette, "Files to keep", None, |ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.log_settings.files_to_keep).range(1..=20),
                    );
                });
                panel_control(ui, palette, "Minimum level to save", None, |ui| {
                    egui::ComboBox::from_id_salt("logs_min_level")
                        .selected_text(self.log_settings.min_level.label())
                        .show_ui(ui, |ui| {
                            for level in crate::launcher_logs::Level::ALL {
                                ui.selectable_value(
                                    &mut self.log_settings.min_level,
                                    level,
                                    level.label(),
                                );
                            }
                        });
                });
                panel_control(ui, palette, "Keep saved logs for", None, |ui| {
                    egui::ComboBox::from_id_salt("log_retention")
                        .selected_text(if self.log_settings.retention_days == 0 { "Until rotated".into() } else { format!("{} days", self.log_settings.retention_days) })
                        .show_ui(ui, |ui| {
                            for days in [0, 1, 7, 14, 30, 90, 365] {
                                let label = if days == 0 { "Until rotated".into() } else { format!("{days} days") };
                                ui.selectable_value(&mut self.log_settings.retention_days, days, label);
                            }
                        });
                });
                panel_help(ui, palette, "File size and count limits apply per PC.");
            });
        });
        settings_card(ui, palette, |ui| {
            panel_title(ui, palette, "Log coverage");
            ui.add_enabled_ui(self.log_settings.save_to_file, |ui| {
                crate::launcher_logs_view::persistence_filters(ui, &mut self.log_settings);
            });
        });
        settings_card(ui, palette, |ui| {
            panel_title(ui, palette, "Saved files");
            panel_help(
                ui,
                palette,
                "Open the folder to review or copy existing log files.",
            );
            if kit::secondary_button(ui, format!("{} Open logs folder", crate::lucide::FOLDER), palette).clicked() {
                if let Some(folder) = crate::launcher_logs::folder() {
                    launcher_core::runtime_work::spawn(move || {
                        #[cfg(windows)]
                        let program = "explorer.exe";
                        #[cfg(target_os = "macos")]
                        let program = "open";
                        #[cfg(not(any(windows, target_os = "macos")))]
                        let program = "xdg-open";
                        let result = std::fs::create_dir_all(&folder)
                            .and_then(|_| std::process::Command::new(program).arg(folder).spawn());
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
            if let Some(warning) = crate::launcher_logs::warning() {
                ui.label(RichText::new(warning).color(palette.warning));
            }
        });
        settings_card(ui, palette, |ui| {
            panel_title(ui, palette, "Clear saved files");
            panel_help(
                ui,
                palette,
                "Delete the log files from disk. This cannot be undone.",
            );
            delete_logs_popup(ui, palette);
        });
        if previous != self.log_settings {
            crate::launcher_logs::configure(self.log_settings.clone());
            self.persist_config();
        }
    }
}
