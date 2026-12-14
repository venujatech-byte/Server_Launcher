#[allow(dead_code)]
impl LauncherApp {
    // ─────────────────────────────────────────────────────────────────────────
    // TAB 1: OVERVIEW & HARDWARE TELEMETRY
    // ─────────────────────────────────────────────────────────────────────────
    fn render_adb_overview_tab(&mut self, ui: &mut Ui, adb_dev: &crate::config::AdbDeviceConfig, telem: &crate::adb::AdbDeviceTelemetry) {
        let p = self.palette();
        let serial = adb_dev.serial.clone();

        ScrollArea::vertical()
            .id_salt("adb_overview_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                // ═════════════════════════════════════════════════════════════
                // PHONE LINK MASTER COCKPIT DECK
                // ═════════════════════════════════════════════════════════════
                let deck_avail_w = ui.available_width();
                let left_w = 340.0_f32.min(deck_avail_w * 0.45);
                let right_w = (deck_avail_w - left_w - 12.0).max(0.0);

                ui.horizontal_top(|ui| {
                    // LEFT COLUMN: Phone Link Hardware Card & Live Notifications Preview
                    Frame::none()
                        .fill(p.bg_card)
                        .rounding(Rounding::same(14.0))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(34, 38, 54)))
                        .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                        .show(ui, |ui| {
                            ui.set_width((left_w - 28.0).max(120.0));
                            ui.vertical(|ui| {
                                // Phone Hardware Preview Box
                            Frame::none()
                                .fill(Color32::from_rgb(14, 16, 24))
                                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(38, 42, 60)))
                                .rounding(Rounding::same(12.0))
                                .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        // Phone bezel miniature
                                        Frame::none()
                                            .fill(Color32::from_rgb(26, 32, 48))
                                            .stroke(Stroke::new(1.5_f32, Color32::from_rgb(56, 189, 248)))
                                            .rounding(Rounding::same(8.0))
                                            .inner_margin(egui::Margin::symmetric(10.0, 14.0))
                                            .show(ui, |ui| {
                                                ui.label(RichText::new(crate::lucide::SMARTPHONE).size(22.0).color(Color32::from_rgb(56, 189, 248)));
                                            });

                                        ui.add_space(10.0);
                                        ui.vertical(|ui| {
                                            let model_name = if telem.model.is_empty() { &adb_dev.name } else { &telem.model };
                                            ui.label(RichText::new(model_name).size(14.0).strong().color(p.text_primary));
                                            ui.add_space(2.0);

                                            // Connection status & Transport
                                            ui.horizontal(|ui| {
                                                let is_wireless = serial.contains(':');
                                                let conn_icon = if is_wireless { crate::lucide::WIFI } else { crate::lucide::USB };
                                                let conn_label = if is_wireless { "Wireless TCP/IP" } else { "USB Debugging" };
                                                ui.label(RichText::new(conn_icon).size(10.5).color(Color32::from_rgb(56, 189, 248)));
                                                ui.label(RichText::new(conn_label).size(9.5).monospace().color(p.text_secondary));
                                                ui.label(RichText::new("•").size(9.5).color(p.text_muted));
                                                ui.label(RichText::new("Saved ADB target").size(9.5).color(p.text_secondary));
                                            });

                                            ui.add_space(2.0);
                                            // Battery & Root Status Row
                                            ui.horizontal(|ui| {
                                                if let Some(pct) = telem.battery_pct {
                                                    let charging = telem.battery_status.as_deref().unwrap_or("").contains("Charging");
                                                    let b_icon = if charging { "⚡" } else { "🔋" };
                                                    let b_col = if pct > 20.0 { Color32::from_rgb(74, 222, 128) } else { Color32::from_rgb(239, 68, 68) };
                                                    ui.label(RichText::new(format!("{} {:.0}%", b_icon, pct)).size(9.5).strong().color(b_col));
                                                    if let Some(temp) = telem.battery_temp_c {
                                                        ui.label(RichText::new("•").size(9.0).color(p.text_muted));
                                                        ui.label(RichText::new(format!("{:.1}°C", temp)).size(9.5).monospace().color(p.text_muted));
                                                    }
                                                    ui.label(RichText::new("•").size(9.0).color(p.text_muted));
                                                }

                                                if telem.is_rooted {
                                                    ui.label(RichText::new("Rooted (su)").size(9.5).strong().color(Color32::from_rgb(168, 85, 247)));
                                                } else {
                                                    ui.label(RichText::new("Unrooted").size(9.5).color(p.text_muted));
                                                }
                                            });
                                        });
                                    });

                                    ui.add_space(10.0);
                                    ui.separator();
                                    ui.add_space(8.0);

                                    // Quick Toggles Row (Phone Link Style)
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 0.0);

                                        // DND Toggle
                                        let dnd_bg = if self.adb_dnd_enabled { Color32::from_rgb(79, 70, 229) } else { p.bg_button };
                                        let dnd_fg = if self.adb_dnd_enabled { Color32::WHITE } else { p.text_secondary };
                                        let btn_dnd = egui::Button::new(RichText::new(format!("{} DND", crate::lucide::BELL_OFF)).size(10.0).color(dnd_fg))
                                            .fill(dnd_bg)
                                            .rounding(Rounding::same(999.0));
                                        if ui.add(btn_dnd).hover_tip("Toggle Do Not Disturb").clicked() {
                                            let enabled = !self.adb_dnd_enabled;
                                            match crate::adb::toggle_dnd(Some(&serial), enabled) {
                                                Ok(_) => self.adb_dnd_enabled = enabled,
                                                Err(e) => self.adb_status_msg = Some((format!("DND failed: {e}"), true, Instant::now())),
                                            }
                                        }

                                        // Audio Mute Toggle
                                        let mute_bg = if self.adb_audio_muted { Color32::from_rgb(220, 38, 38) } else { p.bg_button };
                                        let mute_fg = if self.adb_audio_muted { Color32::WHITE } else { p.text_secondary };
                                        let btn_mute = egui::Button::new(RichText::new(format!("{} Audio", if self.adb_audio_muted { crate::lucide::VOLUME_X } else { crate::lucide::VOLUME_2 })).size(10.0).color(mute_fg))
                                            .fill(mute_bg)
                                            .rounding(Rounding::same(999.0));
                                        if ui.add(btn_mute).hover_tip("Toggle Audio Mute").clicked() {
                                            match crate::adb::toggle_mute(Some(&serial)) {
                                                Ok(_) => self.adb_audio_muted = !self.adb_audio_muted,
                                                Err(e) => self.adb_status_msg = Some((format!("Audio control failed: {e}"), true, Instant::now())),
                                            }
                                        }

                                        // Media Play/Pause
                                        let media_icon = if self.adb_media_playing { crate::lucide::PAUSE } else { crate::lucide::PLAY };
                                        let btn_media = egui::Button::new(RichText::new(format!("{} Media", media_icon)).size(10.0).color(p.text_secondary))
                                            .fill(p.bg_button)
                                            .rounding(Rounding::same(999.0));
                                        if ui.add(btn_media).hover_tip("Play/Pause Media playback").clicked() {
                                            match crate::adb::media_play_pause(Some(&serial)) {
                                                Ok(_) => self.adb_media_playing = !self.adb_media_playing,
                                                Err(e) => self.adb_status_msg = Some((format!("Media control failed: {e}"), true, Instant::now())),
                                            }
                                        }

                                        // Screen Lock
                                        let btn_lock = egui::Button::new(RichText::new(format!("{} Lock", crate::lucide::LOCK)).size(10.0).color(p.text_secondary))
                                            .fill(p.bg_button)
                                            .rounding(Rounding::same(999.0));
                                        if ui.add(btn_lock).hover_tip("Lock/Wake screen (Power)").clicked() {
                                            let _ = crate::adb::send_keyevent(&serial, 26);
                                        }
                                    });
                                });

                            ui.add_space(10.0);

                            // Live Notifications Preview Card
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(crate::lucide::BELL).size(13.0).color(Color32::from_rgb(251, 191, 36)));
                                ui.label(RichText::new("Notifications").size(12.0).strong().color(p.text_primary));

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let btn_view_all = egui::Button::new(RichText::new("View all →").size(9.5).color(Color32::from_rgb(56, 189, 248)))
                                        .fill(Color32::TRANSPARENT);
                                    if ui.add(btn_view_all).clicked() {
                                        self.adb_active_subtab = AdbSubTab::Notifications;
                                    }
                                });
                            });

                            ui.add_space(6.0);

                            if self.adb_queries_loaded.insert("notifications".to_string()) {
                                self.adb_notifications = crate::adb::get_notifications(Some(&serial));
                            }

                            // Show top 2 preview notifications
                            for notif in self.adb_notifications.iter().take(2) {
                                Frame::none()
                                    .fill(Color32::from_rgb(16, 18, 26))
                                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(28, 32, 46)))
                                    .rounding(Rounding::same(8.0))
                                    .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(&notif.app_name).size(9.5).monospace().color(Color32::from_rgb(56, 189, 248)));
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                ui.label(RichText::new(&notif.time_str).size(8.5).color(p.text_muted));
                                            });
                                        });
                                        ui.label(RichText::new(&notif.title).size(11.0).strong().color(p.text_primary));
                                        ui.add(egui::Label::new(RichText::new(&notif.text).size(9.5).color(p.text_secondary)).truncate());
                                    });
                                ui.add_space(4.0);
                            }
                            });
                        });

                    ui.add_space(12.0);

                    // RIGHT COLUMN: Quick Communications & Apps Launchpad
                    Frame::none()
                        .fill(p.bg_card)
                        .rounding(Rounding::same(14.0))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(34, 38, 54)))
                        .inner_margin(egui::Margin::symmetric(16.0, 14.0))
                        .show(ui, |ui| {
                            ui.set_width((right_w - 32.0).max(120.0));
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(crate::lucide::STORAGE).size(14.0).color(p.accent));
                                    ui.label(RichText::new("DEVICE STORAGE & MEMORY").size(11.0).monospace().strong().color(p.text_primary));
                                });

                                ui.add_space(10.0);

                                // /data Partition
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Internal Storage (/data)").size(11.0).strong().color(p.text_primary));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if let (Some(total), Some(free)) = (telem.storage_internal_total_gb, telem.storage_internal_free_gb) {
                                            let used = (total - free).max(0.0);
                                            let pct = if total > 0.0 { (used / total) * 100.0 } else { 0.0 };
                                            ui.label(RichText::new(format!("{:.1} GB / {:.1} GB ({:.0}%)", used, total, pct)).size(10.0).monospace().color(p.text_secondary));
                                        } else {
                                            ui.label(RichText::new("Scanning...").size(10.0).color(p.text_muted));
                                        }
                                    });
                                });

                                ui.add_space(4.0);
                                if let (Some(total), Some(free)) = (telem.storage_internal_total_gb, telem.storage_internal_free_gb) {
                                    let used = (total - free).max(0.0);
                                    let pct = if total > 0.0 { used / total } else { 0.0 };
                                    ui.add(egui::ProgressBar::new(pct).text(format!("{:.1} GB Free", free)).animate(false));
                                } else {
                                    ui.add(egui::ProgressBar::new(0.0).text("Measuring storage..."));
                                }

                                ui.add_space(12.0);

                                // /sdcard Partition
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Shared Storage (/sdcard)").size(11.0).strong().color(p.text_primary));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if let (Some(total), Some(free)) = (telem.storage_sdcard_total_gb, telem.storage_sdcard_free_gb) {
                                            let used = (total - free).max(0.0);
                                            let pct = if total > 0.0 { (used / total) * 100.0 } else { 0.0 };
                                            ui.label(RichText::new(format!("{:.1} GB / {:.1} GB ({:.0}%)", used, total, pct)).size(10.0).monospace().color(p.text_secondary));
                                        } else {
                                            ui.label(RichText::new("Scanning...").size(10.0).color(p.text_muted));
                                        }
                                    });
                                });

                                ui.add_space(4.0);
                                if let (Some(total), Some(free)) = (telem.storage_sdcard_total_gb, telem.storage_sdcard_free_gb) {
                                    let used = (total - free).max(0.0);
                                    let pct = if total > 0.0 { used / total } else { 0.0 };
                                    ui.add(egui::ProgressBar::new(pct).text(format!("{:.1} GB Free", free)).animate(false));
                                } else {
                                    ui.add(egui::ProgressBar::new(0.0).text("Measuring storage..."));
                                }

                                ui.add_space(14.0);
                                ui.separator();
                                ui.add_space(10.0);

                                // Quick Tools Deck
                                ui.label(RichText::new("DEVICE CONTROL SHORTCUTS").size(9.5).monospace().strong().color(p.text_muted));
                                ui.add_space(6.0);

                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);

                                    let btn_term = egui::Button::new(RichText::new(format!("{} Terminal", crate::lucide::TERMINAL)).size(10.5).color(p.text_primary))
                                        .fill(p.bg_button)
                                        .rounding(Rounding::same(6.0));
                                    if ui.add(btn_term).clicked() {
                                        self.adb_active_subtab = AdbSubTab::Terminal;
                                    }

                                    let btn_mirror = egui::Button::new(RichText::new(format!("{} Mirror", crate::lucide::SCREEN_SHARE)).size(10.5).color(Color32::from_rgb(168, 85, 247)))
                                        .fill(Color32::from_rgb(35, 20, 45))
                                        .rounding(Rounding::same(6.0));
                                    if ui.add(btn_mirror).clicked() {
                                        self.adb_active_subtab = AdbSubTab::ScreenShare;
                                    }

                                    let btn_apps = egui::Button::new(RichText::new(format!("{} Apps", crate::lucide::BOX)).size(10.5).color(p.text_primary))
                                        .fill(p.bg_button)
                                        .rounding(Rounding::same(6.0));
                                    if ui.add(btn_apps).clicked() {
                                        self.adb_active_subtab = AdbSubTab::Apps;
                                    }

                                    let btn_files = egui::Button::new(RichText::new(format!("{} Files", crate::lucide::FOLDER)).size(10.5).color(p.text_primary))
                                        .fill(p.bg_button)
                                        .rounding(Rounding::same(6.0));
                                    if ui.add(btn_files).clicked() {
                                        self.adb_active_subtab = AdbSubTab::Storage;
                                    }

                                    let btn_reboot = egui::Button::new(RichText::new(format!("{} Reboot", crate::lucide::REFRESH_CW)).size(10.5).color(Color32::from_rgb(248, 113, 113)))
                                        .fill(Color32::from_rgb(45, 20, 20))
                                        .rounding(Rounding::same(6.0));
                                    if ui.add(btn_reboot).hover_tip("Reboot Android Device").clicked() {
                                        let _ = crate::adb::reboot_device(&serial, "system");
                                    }
                                });
                            });
                        });
                });

                ui.add_space(12.0);

                // Two columns keep hardware cards readable in narrow windows.
                ui.columns(2, |cols| {
                    // Col 1: Platform & OS
                    Frame::none().fill(p.bg_card).rounding(Rounding::same(10.0)).inner_margin(egui::Margin::symmetric(12.0, 10.0)).show(&mut cols[0], |ui| {
                        ui.label(RichText::new("ANDROID PLATFORM").size(9.0).monospace().color(p.text_muted));
                        ui.add_space(4.0);
                        ui.label(RichText::new(if telem.android_version.is_empty() { "Android version unavailable".to_string() } else { format!("Android {}", telem.android_version) }).size(16.0).strong().color(p.text_primary));
                        ui.label(RichText::new(if telem.api_level == 0 { "API Level: unavailable".to_string() } else { format!("API Level: {}", telem.api_level) }).size(10.5).color(p.text_secondary));
                        ui.label(RichText::new(format!("Patch: {}", if telem.security_patch.is_empty() { "Unavailable" } else { &telem.security_patch })).size(9.5).monospace().color(p.text_muted));
                    });

                    // Col 2: Hardware & SoC
                    Frame::none().fill(p.bg_card).rounding(Rounding::same(10.0)).inner_margin(egui::Margin::symmetric(12.0, 10.0)).show(&mut cols[1], |ui| {
                        ui.label(RichText::new("DEVICE HARDWARE").size(9.0).monospace().color(p.text_muted));
                        ui.add_space(4.0);
                        let model_name = if telem.model.is_empty() { &adb_dev.name } else { &telem.model };
                        ui.label(RichText::new(model_name).size(15.0).strong().color(p.text_primary));
                        ui.label(RichText::new(format!("Brand: {}", if telem.brand.is_empty() { "Unavailable" } else { &telem.brand })).size(10.5).color(p.text_secondary));
                        ui.label(RichText::new(format!("ABI: {}", if telem.cpu_abi.is_empty() { "Unavailable" } else { &telem.cpu_abi })).size(9.5).monospace().color(p.text_muted));
                    });

                    // Col 3: Battery & Power
                    Frame::none().fill(p.bg_card).rounding(Rounding::same(10.0)).inner_margin(egui::Margin::symmetric(12.0, 10.0)).show(&mut cols[0], |ui| {
                        ui.label(RichText::new("BATTERY & THERMAL").size(9.0).monospace().color(p.text_muted));
                        ui.add_space(4.0);
                        if let Some(pct) = telem.battery_pct {
                            ui.label(RichText::new(format!("{:.0}%", pct)).size(16.0).strong().color(p.accent));
                        } else {
                            ui.label(RichText::new("--%").size(16.0).strong().color(p.text_muted));
                        }
                        ui.label(RichText::new(telem.battery_status.as_deref().unwrap_or("Battery status unavailable")).size(10.5).color(p.text_secondary));
                        if let Some(t) = telem.battery_temp_c {
                            ui.label(RichText::new(format!("Temp: {:.1} °C", t)).size(9.5).monospace().color(p.text_muted));
                        } else {
                            ui.label(RichText::new("Temp: --").size(9.5).monospace().color(p.text_muted));
                        }
                    });

                    // Col 4: Display & Security
                    Frame::none().fill(p.bg_card).rounding(Rounding::same(10.0)).inner_margin(egui::Margin::symmetric(12.0, 10.0)).show(&mut cols[1], |ui| {
                        ui.label(RichText::new("DISPLAY & SECURITY").size(9.0).monospace().color(p.text_muted));
                        ui.add_space(4.0);
                        let res_str = if telem.screen_res.is_empty() { "Unknown" } else { &telem.screen_res };
                        ui.label(RichText::new(res_str).size(15.0).strong().color(p.text_primary));
                        let dpi_str = if telem.screen_dpi.is_empty() { "-- DPI" } else { &telem.screen_dpi };
                        ui.label(RichText::new(dpi_str).size(10.5).color(p.text_secondary));
                        let root_str = if telem.is_rooted { "Rooted (su)" } else { "Unrooted" };
                        let selinux_str = if telem.selinux.is_empty() { "--" } else { &telem.selinux };
                        ui.label(RichText::new(format!("SELinux: {} • {}", selinux_str, root_str)).size(9.5).monospace().color(p.text_muted));
                    });
                });

                ui.add_space(10.0);

                // Row 2: Storage Partitions
                ui.columns(2, |cols| {
                    // /data Partition
                    Frame::none().fill(p.bg_card).rounding(Rounding::same(10.0)).inner_margin(egui::Margin::symmetric(14.0, 12.0)).show(&mut cols[0], |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::lucide::STORAGE).size(13.0).color(p.accent));
                            ui.label(RichText::new("INTERNAL STORAGE (/data)").size(10.0).monospace().strong().color(p.text_secondary));
                        });
                        ui.add_space(6.0);
                        if let (Some(total), Some(free)) = (telem.storage_internal_total_gb, telem.storage_internal_free_gb) {
                            let used = (total - free).max(0.0);
                            let pct = if total > 0.0 { (used / total).clamp(0.0, 1.0) } else { 0.0 };
                            ui.add(egui::ProgressBar::new(pct).text(format!("{:.1} GB used of {:.1} GB ({:.0}%)", used, total, pct * 100.0)).animate(false));
                        } else {
                            ui.label(RichText::new("Storage metrics unavailable").size(11.0).color(p.text_muted));
                        }
                    });

                    // /sdcard Partition
                    Frame::none().fill(p.bg_card).rounding(Rounding::same(10.0)).inner_margin(egui::Margin::symmetric(14.0, 12.0)).show(&mut cols[1], |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::lucide::FOLDER).size(13.0).color(Color32::from_rgb(56, 189, 248)));
                            ui.label(RichText::new("SHARED STORAGE (/sdcard)").size(10.0).monospace().strong().color(p.text_secondary));
                        });
                        ui.add_space(6.0);
                        if let (Some(total), Some(free)) = (telem.storage_sdcard_total_gb, telem.storage_sdcard_free_gb) {
                            let used = (total - free).max(0.0);
                            let pct = if total > 0.0 { (used / total).clamp(0.0, 1.0) } else { 0.0 };
                            ui.add(egui::ProgressBar::new(pct).text(format!("{:.1} GB used of {:.1} GB ({:.0}%)", used, total, pct * 100.0)).animate(false));
                        } else {
                            ui.label(RichText::new("Shared storage unavailable or not mounted").size(11.0).color(p.text_muted));
                        }
                    });
                });

                ui.add_space(10.0);

                // Row 3: Hardware Simulation & Remote Touchpad
                Frame::none()
                    .fill(p.bg_card)
                    .rounding(Rounding::same(10.0))
                    .inner_margin(egui::Margin::symmetric(16.0, 14.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::lucide::GAUGE).size(14.0).color(p.accent));
                            ui.label(RichText::new("HARDWARE CONTROLS & REMOTE INPUT").size(11.0).monospace().strong().color(p.text_primary));
                        });

                        ui.add_space(10.0);

                        // Buttons grid
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);

                            // Power Button (26)
                            let btn_pwr = egui::Button::new(RichText::new(format!("{} Power", crate::lucide::POWER)).size(11.0).color(p.text_primary))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0))
                                .min_size(Vec2::new(90.0, 30.0));
                            if ui.add(btn_pwr).hover_tip("Toggle device power / lock screen (Keycode 26)").clicked() {
                                let _ = crate::adb::send_keyevent(&serial, 26);
                            }

                            // Volume Up (24)
                            let btn_vup = egui::Button::new(RichText::new("🔊 Volume +").size(11.0).color(p.text_primary))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0))
                                .min_size(Vec2::new(90.0, 30.0));
                            if ui.add(btn_vup).clicked() {
                                let _ = crate::adb::send_keyevent(&serial, 24);
                            }

                            // Volume Down (25)
                            let btn_vdn = egui::Button::new(RichText::new("🔉 Volume -").size(11.0).color(p.text_primary))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0))
                                .min_size(Vec2::new(90.0, 30.0));
                            if ui.add(btn_vdn).clicked() {
                                let _ = crate::adb::send_keyevent(&serial, 25);
                            }

                            // Back (4)
                            let btn_back = egui::Button::new(RichText::new("◀ Back").size(11.0).color(p.text_primary))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0))
                                .min_size(Vec2::new(80.0, 30.0));
                            if ui.add(btn_back).clicked() {
                                let _ = crate::adb::send_keyevent(&serial, 4);
                            }

                            // Home (3)
                            let btn_home = egui::Button::new(RichText::new("⌂ Home").size(11.0).color(p.text_primary))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0))
                                .min_size(Vec2::new(80.0, 30.0));
                            if ui.add(btn_home).clicked() {
                                let _ = crate::adb::send_keyevent(&serial, 3);
                            }

                            // Recents (187)
                            let btn_rec = egui::Button::new(RichText::new("▢ Recents").size(11.0).color(p.text_primary))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0))
                                .min_size(Vec2::new(80.0, 30.0));
                            if ui.add(btn_rec).clicked() {
                                let _ = crate::adb::send_keyevent(&serial, 187);
                            }

                            // Screenshot
                            let btn_shot = egui::Button::new(RichText::new("📸 Screenshot").size(11.0).strong().color(Color32::WHITE))
                                .fill(p.accent)
                                .rounding(Rounding::same(6.0))
                                .min_size(Vec2::new(100.0, 30.0));
                            if ui.add(btn_shot).hover_tip("Capture device screen and save to Pictures/Screenshots").clicked() {
                                let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
                                let shot_dir = PathBuf::from(home).join("Pictures/Screenshots");
                                let _ = std::fs::create_dir_all(&shot_dir);
                                let now_str = chrono::Local::now().format("%Y%m%d_%H%M%S").to_string();
                                let dest = shot_dir.join(format!("android_screenshot_{}.png", now_str));
                                match crate::adb::take_screenshot(&serial, &dest) {
                                    Ok(_) => {
                                        self.adb_status_msg = Some((format!("Saved screenshot to {}", dest.display()), false, Instant::now()));
                                    }
                                    Err(err) => {
                                        self.adb_status_msg = Some((format!("Screenshot error: {}", err), true, Instant::now()));
                                    }
                                }
                            }
                        });

                        ui.add_space(10.0);

                        // Text Injector Row
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Inject Text:").size(11.0).color(p.text_secondary));
                            ui.add(egui::TextEdit::singleline(&mut self.adb_input_text_field).hint_text("Type message or URL to inject into Android device...").desired_width(320.0));
                            let btn_send = egui::Button::new(RichText::new("Send to Device").size(11.0).color(p.text_primary))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0));
                            if ui.add(btn_send).clicked() {
                                let txt = self.adb_input_text_field.trim();
                                if !txt.is_empty() {
                                    let _ = crate::adb::send_text(&serial, txt);
                                    self.adb_input_text_field.clear();
                                }
                            }
                        });
                    });

                // Status Message Banner
                if let Some((ref msg, is_err, time)) = self.adb_status_msg {
                    if time.elapsed().as_secs() < 6 {
                        ui.add_space(8.0);
                        let bg_col = if is_err { Color32::from_rgb(220, 38, 38).gamma_multiply(0.2) } else { p.accent.gamma_multiply(0.2) };
                        let fg_col = if is_err { Color32::from_rgb(248, 113, 113) } else { p.accent };
                        Frame::none()
                            .fill(bg_col)
                            .rounding(Rounding::same(6.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new(msg).size(10.5).color(fg_col));
                            });
                    }
                }
            });
    }
}
