#[allow(dead_code)]
impl LauncherApp {
    // ═════════════════════════════════════════════════════════════════════════
    // TAB 6: PHONE LINK NOTIFICATIONS CENTER
    // ═════════════════════════════════════════════════════════════════════════
    fn render_adb_notifications_tab(&mut self, ui: &mut Ui, adb_dev: &crate::config::AdbDeviceConfig) {
        let p = self.palette();
        let serial = adb_dev.serial.clone();

        if self.adb_queries_loaded.insert("notifications".to_string()) {
            self.adb_notifications = crate::adb::get_notifications(Some(&serial));
        }

        let mut action_dismiss: Option<String> = None;
        let mut action_reply: Option<String> = None;
        let mut action_call: Option<String> = None;

        ScrollArea::vertical()
            .id_salt("adb_notifications_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Header Bar
                Frame::none()
                    .fill(p.bg_card)
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(16.0, 12.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::lucide::BELL).size(16.0).color(Color32::from_rgb(251, 191, 36)));
                            ui.label(RichText::new("Live Notifications").size(15.0).strong().color(p.text_primary));
                            ui.label(RichText::new(format!("({} active)", self.adb_notifications.len())).size(11.0).color(p.text_muted));

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let btn_clear = egui::Button::new(RichText::new("Clear All").size(10.5).color(Color32::from_rgb(248, 113, 113)))
                                    .fill(Color32::from_rgb(45, 20, 20))
                                    .rounding(Rounding::same(6.0));
                                if ui.add(btn_clear).clicked() {
                                    self.adb_notifications.clear();
                                }

                                ui.add_space(8.0);

                                let btn_refresh = egui::Button::new(RichText::new(format!("{} Refresh", crate::lucide::REFRESH_CW)).size(10.5).color(p.text_secondary))
                                    .fill(p.bg_button)
                                    .rounding(Rounding::same(6.0));
                                if ui.add(btn_refresh).clicked() {
                                    self.adb_notifications = crate::adb::get_notifications(Some(&serial));
                                }
                            });
                        });
                    });

                ui.add_space(8.0);

                // Notifications Search Filter
                Frame::none()
                    .fill(Color32::from_rgb(14, 15, 22))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(34, 38, 54)))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::lucide::SEARCH).size(12.0).color(p.text_muted));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.adb_notifications_filter)
                                    .hint_text("Search notifications by app, title, or message...")
                                    .frame(false)
                                    .desired_width(ui.available_width()),
                            );
                        });
                    });

                ui.add_space(10.0);

                let notif_q = self.adb_notifications_filter.to_lowercase();

                // Notifications List
                for notif in &self.adb_notifications {
                    if !notif_q.is_empty()
                        && !notif.app_name.to_lowercase().contains(&notif_q)
                        && !notif.title.to_lowercase().contains(&notif_q)
                        && !notif.text.to_lowercase().contains(&notif_q)
                    {
                        continue;
                    }
                    let notif_clone = notif.clone();
                    let (app_icon, app_color) = match notif.package.as_str() {
                        pkg if pkg.contains("outlook") || pkg.contains("email") => (crate::lucide::FILE_TEXT, Color32::from_rgb(56, 189, 248)),
                        pkg if pkg.contains("messaging") || pkg.contains("sms") => (crate::lucide::MESSAGE_SQUARE, Color32::from_rgb(99, 102, 241)),
                        pkg if pkg.contains("dialer") || pkg.contains("phone") => (crate::lucide::PHONE, Color32::from_rgb(34, 197, 94)),
                        _ => (crate::lucide::BELL, Color32::from_rgb(251, 191, 36)),
                    };

                    Frame::none()
                        .fill(Color32::from_rgb(18, 20, 29))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(34, 38, 54)))
                        .rounding(Rounding::same(12.0))
                        .inner_margin(egui::Margin::symmetric(16.0, 12.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                Frame::none()
                                    .fill(app_color.gamma_multiply(0.2))
                                    .rounding(Rounding::same(8.0))
                                    .inner_margin(egui::Margin::symmetric(8.0, 8.0))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(app_icon).size(16.0).color(app_color));
                                    });

                                ui.add_space(10.0);
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(&notif.app_name).size(10.5).monospace().color(app_color));
                                        ui.label(RichText::new("•").size(9.5).color(p.text_muted));
                                        ui.label(RichText::new(&notif.time_str).size(9.5).color(p.text_muted));
                                    });
                                    ui.label(RichText::new(&notif.title).size(13.0).strong().color(p.text_primary));
                                    ui.label(RichText::new(&notif.text).size(11.0).color(p.text_secondary));
                                });

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let btn_dismiss = egui::Button::new(RichText::new("Dismiss").size(10.0).color(p.text_muted))
                                        .fill(p.bg_button)
                                        .rounding(Rounding::same(6.0));
                                    if ui.add(btn_dismiss).clicked() {
                                        action_dismiss = Some(notif_clone.id.clone());
                                    }

                                    ui.add_space(6.0);

                                    if notif.package.contains("dialer") || notif.title.contains("Call") {
                                        let btn_call = egui::Button::new(RichText::new("📞 Call Back").size(10.0).strong().color(Color32::WHITE))
                                            .fill(Color32::from_rgb(22, 163, 74))
                                            .rounding(Rounding::same(6.0));
                                        if ui.add(btn_call).clicked() {
                                            action_call = Some(notif_clone.title.clone());
                                        }
                                    } else {
                                        let btn_reply = egui::Button::new(RichText::new("💬 Reply").size(10.0).strong().color(Color32::WHITE))
                                            .fill(Color32::from_rgb(79, 70, 229))
                                            .rounding(Rounding::same(6.0));
                                        if ui.add(btn_reply).clicked() {
                                            action_reply = Some(notif_clone.title.clone());
                                        }
                                    }
                                });
                            });
                        });
                    ui.add_space(8.0);
                }
            });

        if let Some(id) = action_dismiss {
            self.adb_notifications.retain(|n| n.id != id);
        }

        if let Some(sender) = action_reply {
            self.adb_sms_selected_contact = Some(sender);
            self.adb_active_subtab = AdbSubTab::Messages;
        }

        if let Some(num) = action_call {
            self.adb_dialer_input = num;
            self.adb_active_subtab = AdbSubTab::Calls;
        }
    }
}
