#[allow(dead_code)]
impl LauncherApp {
    fn render_adb_header_bar(&mut self, ui: &mut Ui, adb_dev: &crate::config::AdbDeviceConfig, telem: &crate::adb::AdbDeviceTelemetry) {
        let p = self.palette();
        let serial = adb_dev.serial.clone();

        Frame::none()
            .fill(p.bg_card)
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(12.0))
            .inner_margin(egui::Margin::symmetric(14.0, 10.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Left: Smartphone icon pill
                    Frame::none()
                        .fill(Color32::from_rgb(14, 40, 58))
                        .rounding(Rounding::same(999.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(crate::lucide::SMARTPHONE).size(16.0).color(Color32::from_rgb(56, 189, 248)));
                        });

                    ui.add_space(6.0);

                    // Title & Specs
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&adb_dev.name).size(15.0).strong().color(p.text_primary));

                            // Connection Type Chip
                            let conn_label = if adb_dev.is_wireless { "Wireless TCP/IP" } else { "USB Debug Link" };
                            Frame::none()
                                .fill(Color32::from_rgb(12, 34, 52))
                                .rounding(Rounding::same(4.0))
                                .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(conn_label).size(9.0).monospace().color(Color32::from_rgb(56, 189, 248)));
                                });

                            if !telem.android_version.is_empty() {
                                Frame::none()
                                    .fill(p.accent_subtle)
                                    .rounding(Rounding::same(4.0))
                                    .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(format!("Android {} (API {})", telem.android_version, telem.api_level)).size(9.0).monospace().color(p.accent));
                                    });
                            }
                        });

                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("Serial: {}", adb_dev.serial)).size(10.0).monospace().color(p.text_muted));
                            if let Some(pct) = telem.battery_pct {
                                ui.label(RichText::new("•").size(9.5).color(p.border));
                                ui.label(RichText::new(format!("Battery: {:.0}%", pct)).size(10.0).monospace().color(p.text_secondary));
                            }
                            if !telem.screen_res.is_empty() {
                                ui.label(RichText::new("•").size(9.5).color(p.border));
                                ui.label(RichText::new(format!("Display: {}", telem.screen_res)).size(10.0).monospace().color(p.text_secondary));
                            }
                        });
                    });

                    // Right Quick Action Buttons
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // Disconnect button
                        let btn_disc = egui::Button::new(RichText::new(format!("{} Disconnect", crate::lucide::LOG_OUT)).size(10.5).color(p.text_secondary))
                            .fill(p.bg_button)
                            .rounding(Rounding::same(6.0));
                        if ui.add(btn_disc).hover_tip("Switch to local host and disconnect").clicked() {
                            self.selected_machine = "local".to_string();
                        }

                        // Reboot dropdown
                        ui.menu_button(RichText::new(format!("{} Reboot ▾", crate::lucide::POWER)).size(10.5).color(p.text_secondary), |ui| {
                            if ui.button("Reboot System").clicked() {
                                let _ = crate::adb::reboot_device(&serial, "system");
                                ui.close_menu();
                            }
                            if ui.button("Reboot to Recovery (TWRP / Lineage)").clicked() {
                                let _ = crate::adb::reboot_device(&serial, "recovery");
                                ui.close_menu();
                            }
                            if ui.button("Reboot to Bootloader / Fastboot").clicked() {
                                let _ = crate::adb::reboot_device(&serial, "bootloader");
                                ui.close_menu();
                            }
                            if ui.button("Reboot to FastbootD").clicked() {
                                let _ = crate::adb::reboot_device(&serial, "fastboot");
                                ui.close_menu();
                            }
                            if ui.button("Reboot to EDL (Emergency Download)").clicked() {
                                let _ = crate::adb::reboot_device(&serial, "edl");
                                ui.close_menu();
                            }
                        });

                        // Refresh Telemetry
                        let btn_ref = egui::Button::new(RichText::new(crate::lucide::REFRESH_CW).size(10.5).color(p.text_secondary))
                            .fill(p.bg_button)
                            .rounding(Rounding::same(6.0));
                        if ui.add(btn_ref).hover_tip("Refresh device telemetry and metrics").clicked() {
                            self.adb_telemetry_cache.remove(&serial);
                            if let Ok(mut results) = self.adb_telemetry_results.lock() {
                                results.remove(&serial);
                            }
                            self.adb_telemetry_pending.remove(&serial);
                            self.schedule_adb_telemetry(&serial, ui.ctx().clone());
                        }

                        // External Shell
                        let btn_term = egui::Button::new(RichText::new(format!("{} Shell", crate::lucide::TERMINAL)).size(10.5).color(p.text_secondary))
                            .fill(p.bg_button)
                            .rounding(Rounding::same(6.0));
                        if ui.add(btn_term).hover_tip("Launch interactive ADB terminal in system emulator").clicked() {
                            match crate::adb::launch_external_adb_terminal(&serial) {
                                Ok(_) => self.adb_status_msg = Some(("External ADB terminal opened".to_string(), false, Instant::now())),
                                Err(e) => self.adb_status_msg = Some((format!("Terminal error: {}", e), true, Instant::now())),
                            }
                        }

                        // Built-in Screen Mirroring Quick Toggle
                        let is_mirror_on = self.adb_mirror_active;
                        let mirror_btn_text = if is_mirror_on {
                            RichText::new(format!("{} Pause Mirror", crate::lucide::PAUSE)).size(10.5).strong().color(Color32::WHITE)
                        } else {
                            RichText::new(format!("{} Screen Share", crate::lucide::SCREEN_SHARE)).size(10.5).strong().color(Color32::WHITE)
                        };
                        let mirror_btn_bg = if is_mirror_on { Color32::from_rgb(220, 38, 38) } else { Color32::from_rgb(2, 132, 199) };

                        let btn_mirror = egui::Button::new(mirror_btn_text)
                            .fill(mirror_btn_bg)
                            .rounding(Rounding::same(6.0));
                        if ui.add(btn_mirror).hover_tip("Open and toggle real-time built-in screen mirroring").clicked() {
                            self.adb_active_subtab = AdbSubTab::ScreenShare;
                            self.adb_mirror_mode = AdbScreenMirrorMode::BuiltIn;
                            if is_mirror_on {
                                self.stop_builtin_mirror();
                            } else {
                                self.start_builtin_mirror(&serial);
                            }
                        }

                        // scrcpy External HD Mirror Quick Toggle
                        let is_scrcpy_on = self.is_scrcpy_active(&serial);
                        let scrcpy_btn_text = if is_scrcpy_on {
                            RichText::new(format!("{} Stop scrcpy", crate::lucide::SQUARE)).size(10.5).strong().color(Color32::WHITE)
                        } else {
                            RichText::new("⚡ scrcpy HD").size(10.5).strong().color(Color32::WHITE)
                        };
                        let scrcpy_btn_bg = if is_scrcpy_on { p.danger } else { Color32::from_rgb(14, 116, 144) };
                        let btn_scrcpy = egui::Button::new(scrcpy_btn_text)
                            .fill(scrcpy_btn_bg)
                            .rounding(Rounding::same(6.0));
                        if ui.add(btn_scrcpy).hover_tip("Launch high-performance external scrcpy display window").clicked() {
                            self.launch_scrcpy_for_device(&serial);
                        }
                    });
                });
            });
    }
}
