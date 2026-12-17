#[allow(dead_code)]
impl LauncherApp {
    // ─────────────────────────────────────────────────────────────────────────
    // ─────────────────────────────────────────────────────────────────────────
    // TAB 7: APPS & PACKAGE MANAGER
    // ─────────────────────────────────────────────────────────────────────────
    fn render_adb_apps_tab(&mut self, ui: &mut Ui, adb_dev: &crate::config::AdbDeviceConfig) {
        let p = self.palette();
        let serial = adb_dev.serial.clone();

        ui.vertical(|ui| {
            // Controls Card
            Frame::none()
                .fill(p.bg_card)
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(crate::lucide::SEARCH).size(12.0).color(p.text_muted));
                        ui.add(egui::TextEdit::singleline(&mut self.adb_package_filter).hint_text("Filter packages...").desired_width(170.0));

                        ui.add_space(8.0);
                        if ui.selectable_label(!self.adb_package_is_system, "Third-Party Apps").clicked() {
                            self.adb_package_is_system = false;
                            self.adb_packages_cache = crate::adb::list_packages(&serial, true);
                        }
                        if ui.selectable_label(self.adb_package_is_system, "System Apps").clicked() {
                            self.adb_package_is_system = true;
                            self.adb_packages_cache = crate::adb::list_packages(&serial, false);
                        }

                        // App count pill
                        let count = self.adb_packages_cache.len();
                        ui.add_space(4.0);
                        Frame::none()
                            .fill(Color32::from_rgb(18, 22, 32))
                            .rounding(Rounding::same(999.0))
                            .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new(format!("{} Packages", count)).size(10.0).monospace().color(p.text_secondary));
                            });

                        // Refresh button on right with clean padding
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(4.0);
                            let btn_ref = egui::Button::new(RichText::new(format!("{} Refresh", crate::lucide::REFRESH_CW)).size(10.5).color(p.text_secondary))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0));
                            if ui.add(btn_ref).clicked() {
                                self.adb_packages_cache = crate::adb::list_packages(&serial, !self.adb_package_is_system);
                            }
                        });
                    });
                });

            ui.add_space(6.0);

            if self.adb_packages_cache.is_empty() {
                self.adb_packages_cache = crate::adb::list_packages(&serial, !self.adb_package_is_system);
            }

            // Package listing with auto_shrink false
            Frame::none()
                .fill(p.bg_card)
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt("adb_apps_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let filter = self.adb_package_filter.to_lowercase();
                            let mut visible_count = 0;
                            let mut uninstall_target: Option<String> = None;
                            let mut clear_target: Option<String> = None;
                            let mut stop_target: Option<String> = None;
                            let mut launch_target: Option<String> = None;

                            for pkg in &self.adb_packages_cache {
                                if !filter.is_empty() && !pkg.name.to_lowercase().contains(&filter) {
                                    continue;
                                }
                                visible_count += 1;

                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(crate::lucide::PACKAGE).size(13.0).color(Color32::from_rgb(56, 189, 248)));
                                    ui.label(RichText::new(&pkg.name).size(11.0).monospace().strong().color(p.text_primary));

                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.add_space(4.0);

                                        // Uninstall (3rd party only)
                                        if !pkg.is_system {
                                            let btn_un = egui::Button::new(RichText::new("Uninstall").size(9.5).color(Color32::from_rgb(239, 68, 68)))
                                                .fill(p.bg_button)
                                                .rounding(Rounding::same(4.0));
                                            if ui.add(btn_un).hover_tip("Uninstall application from device").clicked() {
                                                uninstall_target = Some(pkg.name.clone());
                                            }
                                        }

                                        // Clear Data
                                        let btn_clr = egui::Button::new(RichText::new("Clear").size(9.5).color(p.text_muted))
                                            .fill(p.bg_button)
                                            .rounding(Rounding::same(4.0));
                                        if ui.add(btn_clr).hover_tip("Clear all app cache & user data").clicked() {
                                            clear_target = Some(pkg.name.clone());
                                        }

                                        // Force Stop
                                        let btn_stp = egui::Button::new(RichText::new("Stop").size(9.5).color(Color32::WHITE))
                                            .fill(p.danger)
                                            .rounding(Rounding::same(4.0));
                                        if ui.add(btn_stp).hover_tip("Force stop running process").clicked() {
                                            stop_target = Some(pkg.name.clone());
                                        }

                                        // Launch
                                        let btn_run = egui::Button::new(RichText::new("Launch").size(9.5).color(Color32::from_rgb(56, 189, 248)))
                                            .fill(p.bg_button)
                                            .rounding(Rounding::same(4.0));
                                        if ui.add(btn_run).hover_tip("Launch main activity on device").clicked() {
                                            launch_target = Some(pkg.name.clone());
                                        }
                                    });
                                });
                                ui.separator();
                            }

                            if visible_count == 0 {
                                ui.vertical_centered(|ui| {
                                    ui.add_space(40.0);
                                    ui.label(RichText::new(crate::lucide::PACKAGE).size(28.0).color(p.text_muted));
                                    ui.add_space(6.0);
                                    ui.label(RichText::new("No packages match current search or category").size(11.0).color(p.text_muted));
                                });
                            }

                            if let Some(pkg_name) = uninstall_target {
                                match crate::adb::uninstall_app(&serial, &pkg_name) {
                                    Ok(_) => {
                                        self.adb_status_msg = Some((format!("Uninstalled {}", pkg_name), false, Instant::now()));
                                        self.adb_packages_cache = crate::adb::list_packages(&serial, !self.adb_package_is_system);
                                    }
                                    Err(e) => self.adb_status_msg = Some((format!("Uninstall failed: {}", e), true, Instant::now())),
                                }
                            }
                            if let Some(pkg_name) = clear_target {
                                match crate::adb::clear_app_data(&serial, &pkg_name) {
                                    Ok(_) => self.adb_status_msg = Some((format!("Cleared data for {}", pkg_name), false, Instant::now())),
                                    Err(e) => self.adb_status_msg = Some((format!("Clear data failed: {}", e), true, Instant::now())),
                                }
                            }
                            if let Some(pkg_name) = stop_target {
                                let _ = crate::adb::force_stop_app(&serial, &pkg_name);
                                self.adb_status_msg = Some((format!("Stopped {}", pkg_name), false, Instant::now()));
                            }
                            if let Some(pkg_name) = launch_target {
                                let _ = crate::adb::launch_app(&serial, &pkg_name);
                                self.adb_status_msg = Some((format!("Launched {}", pkg_name), false, Instant::now()));
                            }
                        });
                });
        });
    }
}
