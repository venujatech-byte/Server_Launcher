#[allow(dead_code)]
impl LauncherApp {
    // ─────────────────────────────────────────────────────────────────────────
    // ─────────────────────────────────────────────────────────────────────────
    // TAB 5: STORAGE SHARE & FILE EXPLORER
    // ─────────────────────────────────────────────────────────────────────────
    fn render_adb_storage_tab(&mut self, ui: &mut Ui, adb_dev: &crate::config::AdbDeviceConfig) {
        let p = self.palette();
        let serial = adb_dev.serial.clone();

        let mut nav_into: Option<String> = None;
        let mut nav_to_exact_path: Option<String> = None;
        let mut pull_target: Option<String> = None;
        let mut delete_target: Option<String> = None;

        ui.vertical(|ui| {
            // Path Navigation and Action Bar Card
            Frame::none()
                .fill(p.bg_card)
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        // Up Button
                        let btn_up = egui::Button::new(RichText::new("⬆ Up").size(11.0).color(p.text_primary))
                            .fill(p.bg_button)
                            .rounding(Rounding::same(6.0));
                        if ui.add(btn_up).clicked() {
                            let mut parts: Vec<&str> = self.adb_file_current_path.split('/').filter(|s| !s.is_empty()).collect();
                            if !parts.is_empty() {
                                parts.pop();
                                nav_to_exact_path = Some(if parts.is_empty() { "/".to_string() } else { format!("/{}", parts.join("/")) });
                            }
                        }

                        ui.add_space(6.0);

                        // Clickable Breadcrumbs
                        ui.horizontal(|ui| {
                            let segments: Vec<String> = self.adb_file_current_path.trim_matches('/').split('/').filter(|s| !s.is_empty()).map(|s| s.to_string()).collect();

                            if ui.link(RichText::new("/").size(12.0).monospace().color(p.text_secondary)).clicked() {
                                nav_to_exact_path = Some("/".to_string());
                            }

                            let mut accumulated = String::new();
                            for (idx, seg) in segments.iter().enumerate() {
                                ui.label(RichText::new("/").size(11.0).monospace().color(p.text_muted));
                                accumulated.push('/');
                                accumulated.push_str(seg);
                                let is_last = idx == segments.len() - 1;
                                let col = if is_last { Color32::from_rgb(56, 189, 248) } else { p.text_secondary };
                                let link = ui.link(RichText::new(seg).size(11.5).monospace().strong().color(col));
                                if link.clicked() && !is_last {
                                    nav_to_exact_path = Some(accumulated.clone());
                                }
                            }
                        });

                        ui.add_space(8.0);
                        // Filter input
                        ui.label(RichText::new(crate::lucide::SEARCH).size(11.0).color(p.text_muted));
                        ui.add(egui::TextEdit::singleline(&mut self.adb_file_filter).hint_text("Filter files...").desired_width(120.0));

                        // Action Buttons on Right with proper spacing
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(4.0);

                            // Refresh
                            let btn_ref = egui::Button::new(RichText::new(format!("{} Refresh", crate::lucide::REFRESH_CW)).size(10.5).color(p.text_secondary))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0));
                            if ui.add(btn_ref).clicked() {
                                if let Ok(entries) = crate::adb::list_directory(&serial, &self.adb_file_current_path) {
                                    self.adb_file_entries = entries;
                                }
                            }

                            // Install APK button
                            let btn_apk = egui::Button::new(RichText::new(format!("{} Install APK", crate::lucide::PACKAGE)).size(11.0).strong().color(Color32::WHITE))
                                .fill(p.accent)
                                .rounding(Rounding::same(6.0));
                            if ui.add(btn_apk).hover_tip("Select .apk from host PC and install to device").clicked() {
                                if let Some(path) = crate::file_picker::FileDialog::new().add_filter("Android APK (*.apk)", &["apk"]).pick_file() {
                                    match crate::adb::install_apk(&serial, &path) {
                                        Ok(_) => self.adb_status_msg = Some(("APK installed successfully".to_string(), false, Instant::now())),
                                        Err(e) => self.adb_status_msg = Some((format!("APK install error: {}", e), true, Instant::now())),
                                    }
                                }
                            }

                            // Push File button
                            let btn_push = egui::Button::new(RichText::new(format!("{} Push File", crate::lucide::UPLOAD)).size(11.0).color(p.text_primary))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0));
                            if ui.add(btn_push).hover_tip("Select local file and push to current folder on device").clicked() {
                                if let Some(path) = crate::file_picker::FileDialog::new().pick_file() {
                                    let dest = format!("{}/{}", self.adb_file_current_path.trim_end_matches('/'), path.file_name().unwrap_or_default().to_string_lossy());
                                    match crate::adb::push_file(&serial, &path, &dest) {
                                        Ok(_) => {
                                            self.adb_status_msg = Some(("File pushed to device".to_string(), false, Instant::now()));
                                            if let Ok(entries) = crate::adb::list_directory(&serial, &self.adb_file_current_path) {
                                                self.adb_file_entries = entries;
                                            }
                                        }
                                        Err(e) => self.adb_status_msg = Some((format!("Push failed: {}", e), true, Instant::now())),
                                    }
                                }
                            }
                        });
                    });
                });

            ui.add_space(6.0);

            // Initial load if empty
            if self.adb_file_entries.is_empty() {
                if let Ok(entries) = crate::adb::list_directory(&serial, &self.adb_file_current_path) {
                    self.adb_file_entries = entries;
                }
            }

            // File Listing Table with Auto-Shrink False to fill available space
            Frame::none()
                .fill(p.bg_card)
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                .show(ui, |ui| {
                    // Header row
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("NAME").size(9.5).monospace().strong().color(p.text_muted));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(8.0);
                            ui.label(RichText::new("ACTIONS").size(9.5).monospace().strong().color(p.text_muted));
                            ui.add_space(50.0);
                            ui.label(RichText::new("SIZE").size(9.5).monospace().strong().color(p.text_muted));
                            ui.add_space(45.0);
                            ui.label(RichText::new("PERMISSIONS").size(9.5).monospace().strong().color(p.text_muted));
                        });
                    });
                    ui.add_space(4.0);
                    ui.separator();
                    ui.add_space(4.0);

                    ScrollArea::vertical()
                        .id_salt("adb_files_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());

                            let filter = self.adb_file_filter.to_lowercase();
                            let mut visible_count = 0;
                            for entry in &self.adb_file_entries {
                                if !filter.is_empty() && !entry.name.to_lowercase().contains(&filter) {
                                    continue;
                                }
                                visible_count += 1;

                                ui.horizontal(|ui| {
                                    let icon = if entry.is_dir { crate::lucide::FOLDER } else { crate::lucide::FILE_TEXT };
                                    let icon_col = if entry.is_dir { Color32::from_rgb(56, 189, 248) } else { p.text_secondary };
                                    ui.label(RichText::new(icon).size(13.0).color(icon_col));

                                    if entry.is_dir {
                                        if ui.link(RichText::new(&entry.name).size(11.5).strong().color(Color32::from_rgb(224, 242, 254))).clicked() {
                                            nav_into = Some(entry.name.clone());
                                        }
                                    } else {
                                        ui.label(RichText::new(&entry.name).size(11.0).color(p.text_primary));
                                    }

                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.add_space(4.0);
                                        if !entry.is_dir {
                                            let btn_del = egui::Button::new(RichText::new(format!("{} Delete", crate::lucide::TRASH)).size(9.5).color(Color32::from_rgb(239, 68, 68)))
                                                .fill(p.bg_button)
                                                .rounding(Rounding::same(4.0));
                                            if ui.add(btn_del).hover_tip("Delete file from Android device").clicked() {
                                                delete_target = Some(entry.name.clone());
                                            }

                                            let btn_dl = egui::Button::new(RichText::new(format!("{} Pull", crate::lucide::DOWNLOAD)).size(9.5).color(p.text_primary))
                                                .fill(p.bg_button)
                                                .rounding(Rounding::same(4.0));
                                            if ui.add(btn_dl).hover_tip("Download to host PC ~/Downloads").clicked() {
                                                pull_target = Some(entry.name.clone());
                                            }

                                            let sz_kb = entry.size_bytes as f64 / 1024.0;
                                            let sz_str = if sz_kb >= 1024.0 { format!("{:.1} MB", sz_kb / 1024.0) } else { format!("{:.0} KB", sz_kb) };
                                            ui.label(RichText::new(sz_str).size(9.5).monospace().color(p.text_muted));
                                        } else {
                                            ui.label(RichText::new("<DIR>").size(9.5).monospace().color(Color32::from_rgb(56, 189, 248)));
                                        }
                                        ui.label(RichText::new(&entry.permissions).size(9.5).monospace().color(Color32::from_rgb(100, 116, 139)));
                                    });
                                });
                                ui.separator();
                            }

                            if visible_count == 0 {
                                ui.vertical_centered(|ui| {
                                    ui.add_space(40.0);
                                    ui.label(RichText::new(crate::lucide::FOLDER_OPEN).size(28.0).color(p.text_muted));
                                    ui.add_space(6.0);
                                    ui.label(RichText::new("Folder is empty or no files match search").size(11.0).color(p.text_muted));
                                });
                            }
                        });
                });

            if let Some(target) = nav_to_exact_path {
                self.adb_file_current_path = target;
                if let Ok(entries) = crate::adb::list_directory(&serial, &self.adb_file_current_path) {
                    self.adb_file_entries = entries;
                }
            }
            if let Some(folder) = nav_into {
                self.adb_file_current_path = format!("{}/{}", self.adb_file_current_path.trim_end_matches('/'), folder);
                if let Ok(entries) = crate::adb::list_directory(&serial, &self.adb_file_current_path) {
                    self.adb_file_entries = entries;
                }
            }
            if let Some(filename) = pull_target {
                let remote = format!("{}/{}", self.adb_file_current_path.trim_end_matches('/'), filename);
                let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
                let dest = PathBuf::from(home).join("Downloads").join(&filename);
                match crate::adb::pull_file(&serial, &remote, &dest) {
                    Ok(_) => self.adb_status_msg = Some((format!("Pulled to {}", dest.display()), false, Instant::now())),
                    Err(e) => self.adb_status_msg = Some((format!("Pull failed: {}", e), true, Instant::now())),
                }
            }
            if let Some(filename) = delete_target {
                let remote = format!("{}/{}", self.adb_file_current_path.trim_end_matches('/'), filename);
                match crate::adb::delete_file(&serial, &remote) {
                    Ok(_) => {
                        self.adb_status_msg = Some((format!("Deleted {}", filename), false, Instant::now()));
                        if let Ok(entries) = crate::adb::list_directory(&serial, &self.adb_file_current_path) {
                            self.adb_file_entries = entries;
                        }
                    }
                    Err(e) => self.adb_status_msg = Some((format!("Delete failed: {}", e), true, Instant::now())),
                }
            }
        });
    }
}
