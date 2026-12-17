include!("cockpit/tauri_handoff.rs");
include!("cockpit/header.rs");
include!("cockpit/overview.rs");
include!("cockpit/screen_share.rs");
include!("cockpit/builtin_mirror.rs");
include!("cockpit/scrcpy.rs");
include!("cockpit/messages.rs");
include!("cockpit/calls.rs");
include!("cockpit/photos.rs");
include!("cockpit/photo_lightbox.rs");
include!("cockpit/notifications.rs");
include!("cockpit/storage.rs");
include!("cockpit/apps.rs");
include!("cockpit/clipboard.rs");
include!("cockpit/terminal.rs");
include!("cockpit/wireless.rs");
include!("cockpit/firmware.rs");

#[allow(dead_code)]
impl LauncherApp {
    fn schedule_adb_telemetry(&mut self, serial: &str, ctx: egui::Context) {
        if !self.adb_telemetry_pending.insert(serial.to_string()) {
            return;
        }
        let serial = serial.to_string();
        let results = self.adb_telemetry_results.clone();
        launcher_core::runtime_work::spawn(move || {
            let telemetry = crate::adb::query_telemetry(&serial);
            if let Ok(mut results) = results.lock() {
                results.insert(serial, telemetry);
            }
            ctx.request_repaint();
        });
    }

    // ═════════════════════════════════════════════════════════════════════════
    // ADB DEVICE COCKPIT VIEW: Full Android Management Center
    // ═════════════════════════════════════════════════════════════════════════
    pub fn render_adb_cockpit_view(&mut self, ctx: &egui::Context, adb_dev: &crate::config::AdbDeviceConfig) {
        let p = self.palette();

        // 1. Fetch telemetry if missing or cached
        let serial = adb_dev.serial.clone();
        if self.adb_data_serial != serial {
            self.adb_data_serial.clone_from(&serial);
            self.adb_queries_loaded.clear();
            self.adb_notifications.clear();
            self.adb_call_logs.clear();
            self.adb_sms_messages.clear();
            self.adb_photos.clear();
            self.adb_photo_preview = None;
        }
        if let Ok(mut results) = self.adb_telemetry_results.lock() {
            if let Some(telem) = results.remove(&serial) {
                self.adb_telemetry_cache.insert(serial.clone(), telem);
                self.adb_telemetry_pending.remove(&serial);
            }
        }
        if !self.adb_telemetry_cache.contains_key(&serial) {
            self.schedule_adb_telemetry(&serial, ctx.clone());
        }
        let telem = self.adb_telemetry_cache.get(&serial).cloned().unwrap_or_default();

        egui::CentralPanel::default()
            .frame(
                Frame::none()
                    .fill(p.bg_main)
                    .stroke(Stroke::NONE)
                    .inner_margin(egui::Margin {
                        left: 12.0,
                        right: 18.0,
                        top: 4.0,
                        bottom: 8.0,
                    }),
            )
            .show(ctx, |ui| {
                // Header Bar (Device metadata capsule & top quick actions)
                self.render_adb_header_bar(ui, adb_dev, &telem);

                ui.add_space(8.0);

                // Navigation Segmented Bar
                self.render_adb_subtabs_bar(ui);

                ui.add_space(8.0);

                // Subtab Content
                match self.adb_active_subtab {
                    AdbSubTab::Overview => self.render_adb_overview_tab(ui, adb_dev, &telem),
                    AdbSubTab::ScreenShare => self.render_adb_screenshare_tab(ui, adb_dev),
                    AdbSubTab::Messages => self.render_adb_messages_tab(ui, adb_dev),
                    AdbSubTab::Calls => self.render_adb_calls_tab(ui, adb_dev),
                    AdbSubTab::Photos => self.render_adb_photos_tab(ui, adb_dev),
                    AdbSubTab::Notifications => self.render_adb_notifications_tab(ui, adb_dev),
                    AdbSubTab::Storage => self.render_adb_storage_tab(ui, adb_dev),
                    AdbSubTab::Apps => self.render_adb_apps_tab(ui, adb_dev),
                    AdbSubTab::Clipboard => self.render_adb_clipboard_tab(ui, adb_dev),
                    AdbSubTab::Terminal => self.render_adb_terminal_tab(ui, adb_dev),
                    AdbSubTab::Wireless => self.render_adb_wireless_tab(ui, adb_dev),
                    AdbSubTab::Firmware => self.render_adb_firmware_tab(ui, adb_dev),
                }
            });

        // Photo Lightbox Dialog Modal
        self.render_adb_photo_lightbox(ctx, &adb_dev.serial);
    }

    fn render_adb_subtabs_bar(&mut self, ui: &mut Ui) {
        let p = self.palette();
        Frame::none()
            .fill(p.bg_card)
            .rounding(Rounding::same(12.0))
            .inner_margin(egui::Margin::symmetric(6.0, 4.0))
            .show(ui, |ui| {
                ScrollArea::horizontal()
                    .id_salt("adb_subtabs_scroll")
                    .auto_shrink([false, true])
                    .max_height(34.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(4.0, 0.0);
                            for tab in AdbSubTab::all() {
                                let is_active = self.adb_active_subtab == *tab;
                                let bg = if is_active { p.accent } else { Color32::TRANSPARENT };
                                let fg = if is_active { p.accent_text } else { p.text_secondary };

                                let badge_str = match tab {
                                    AdbSubTab::Messages => {
                                        let count = self.adb_sms_messages.iter().filter(|m| !m.is_outgoing).count();
                                        if count > 0 { format!(" ({})", count) } else { String::new() }
                                    }
                                    AdbSubTab::Calls => {
                                        let count = self.adb_call_logs.iter().filter(|c| c.call_type == crate::adb::AdbCallType::Missed).count();
                                        if count > 0 { format!(" ({})", count) } else { String::new() }
                                    }
                                    AdbSubTab::Notifications => {
                                        if !self.adb_notifications.is_empty() {
                                            format!(" ({})", self.adb_notifications.len())
                                        } else {
                                            String::new()
                                        }
                                    }
                                    AdbSubTab::Photos => {
                                        if !self.adb_photos.is_empty() {
                                            format!(" ({})", self.adb_photos.len())
                                        } else {
                                            String::new()
                                        }
                                    }
                                    _ => String::new(),
                                };

                                let btn = egui::Button::new(
                                    RichText::new(format!("{} {}{}", tab.icon(), tab.label(), badge_str))
                                        .size(11.0)
                                        .strong()
                                        .color(fg),
                                )
                                .fill(bg)
                                .rounding(Rounding::same(999.0))
                                .min_size(Vec2::new(0.0, 28.0));

                                if ui.add(btn).clicked() {
                                    self.adb_active_subtab = *tab;
                                }
                            }
                        });
                    });
            });
    }
}

/// Renders a Nocturnal Command empty state card with icon badge, headline, subtitle, and action button.
#[allow(dead_code)]
fn render_empty_state_card(
    ui: &mut Ui,
    p: &crate::theme::ThemePalette,
    icon: &'static str,
    icon_color: Color32,
    headline: &str,
    subtitle: &str,
    button_label: Option<&str>,
) -> bool {
    let mut clicked = false;
    Frame::none()
        .fill(Color32::from_rgb(15, 17, 24))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(30, 34, 48)))
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::symmetric(24.0, 32.0))
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                Frame::none()
                    .fill(icon_color.gamma_multiply(0.12))
                    .stroke(Stroke::new(1.0_f32, icon_color.gamma_multiply(0.35)))
                    .rounding(Rounding::same(999.0))
                    .inner_margin(egui::Margin::symmetric(14.0, 14.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new(icon).size(26.0).color(icon_color));
                    });

                ui.add_space(10.0);
                ui.label(RichText::new(headline).size(14.0).strong().color(p.text_primary));
                ui.add_space(4.0);
                ui.label(RichText::new(subtitle).size(10.5).color(p.text_secondary));

                if let Some(lbl) = button_label {
                    ui.add_space(14.0);
                    let btn = egui::Button::new(RichText::new(lbl).size(10.5).strong().color(p.accent))
                        .fill(p.bg_button)
                        .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.35)))
                        .rounding(Rounding::same(8.0))
                        .min_size(Vec2::new(110.0, 26.0));
                    if ui.add(btn).clicked() {
                        clicked = true;
                    }
                }
            });
        });
    clicked
}
