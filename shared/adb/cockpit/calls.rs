#[allow(dead_code)]
impl LauncherApp {
    // ═════════════════════════════════════════════════════════════════════════
    // TAB 4: PHONE LINK CALLS & KEYPAD DIALER
    // ═════════════════════════════════════════════════════════════════════════
    // TAB 4: PHONE LINK CALLS & KEYPAD DIALER
    // ═════════════════════════════════════════════════════════════════════════
    fn render_adb_calls_tab(&mut self, ui: &mut Ui, adb_dev: &crate::config::AdbDeviceConfig) {
        let p = self.palette();
        let serial = adb_dev.serial.clone();

        if self.adb_queries_loaded.insert("calls".to_string()) {
            self.adb_call_logs = crate::adb::get_call_logs(Some(&serial));
        }

        let mut action_call: Option<String> = None;
        let mut action_hangup = false;

        ScrollArea::vertical()
            .id_salt("adb_calls_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let avail_w = ui.available_width();
                let left_w = 360.0_f32.min(avail_w * 0.45);
                let right_w = (avail_w - left_w - 12.0).max(0.0);
                ui.horizontal_top(|ui| {
                    // LEFT COLUMN: Recent Calls History (360px)
                    Frame::none()
                        .fill(p.bg_card)
                        .rounding(Rounding::same(12.0))
                        .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                        .show(ui, |ui| {
                            ui.set_width((left_w - 28.0).max(120.0));
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                ui.label(RichText::new(crate::lucide::PHONE).size(15.0).color(Color32::from_rgb(74, 222, 128)));
                                ui.label(RichText::new("Calls & Call Log").size(15.0).strong().color(p.text_primary));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let btn_refresh = egui::Button::new(RichText::new(crate::lucide::REFRESH_CW).size(12.0).color(p.text_muted))
                                        .fill(p.bg_button)
                                        .rounding(Rounding::same(6.0));
                                    if ui.add(btn_refresh).hover_tip("Refresh call log").clicked() {
                                        self.adb_call_logs = crate::adb::get_call_logs(Some(&serial));
                                    }
                                });
                            });

                            ui.add_space(8.0);

                            // Search bar
                            Frame::none()
                                .fill(Color32::from_rgb(14, 15, 22))
                                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(34, 38, 54)))
                                .rounding(Rounding::same(8.0))
                                .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(crate::lucide::SEARCH).size(12.0).color(p.text_muted));
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.adb_call_search)
                                                .hint_text("Search contacts or number...")
                                                .frame(false)
                                                .desired_width(ui.available_width()),
                                        );
                                    });
                                });

                            ui.add_space(10.0);

                            let query = self.adb_call_search.to_lowercase();

                            if self.adb_call_logs.is_empty() {
                                let clicked = render_empty_state_card(
                                    ui,
                                    &p,
                                    crate::lucide::PHONE,
                                    Color32::from_rgb(74, 222, 128),
                                    "No Recent Calls",
                                    "Call history is empty on this device.",
                                    Some("Refresh Call Log"),
                                );
                                if clicked {
                                    self.adb_call_logs = crate::adb::get_call_logs(Some(&serial));
                                }
                            } else {
                                ScrollArea::vertical()
                                    .id_salt("adb_call_log_items_scroll")
                                    .max_height(560.0)
                                    .show(ui, |ui| {
                                        for entry in &self.adb_call_logs {
                                            if !query.is_empty()
                                                && !entry.name.to_lowercase().contains(&query)
                                                && !entry.number.contains(&query)
                                            {
                                                continue;
                                            }

                                            let (type_color, type_icon) = match entry.call_type {
                                                crate::adb::AdbCallType::Missed => (Color32::from_rgb(239, 68, 68), "📞 Missed"),
                                                crate::adb::AdbCallType::Incoming => (Color32::from_rgb(34, 197, 94), "📞 Incoming"),
                                                crate::adb::AdbCallType::Outgoing => (Color32::from_rgb(6, 182, 212), "📞 Outgoing"),
                                            };

                                            Frame::none()
                                                .fill(Color32::from_rgb(18, 20, 29))
                                                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(28, 30, 42)))
                                                .rounding(Rounding::same(10.0))
                                                .inner_margin(egui::Margin::symmetric(10.0, 9.0))
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        let initials: String = entry
                                                            .name
                                                            .split_whitespace()
                                                            .filter_map(|w| w.chars().next())
                                                            .take(2)
                                                            .collect();
                                                        let avatar_initials = if initials.is_empty() { "U".to_string() } else { initials.to_uppercase() };

                                                        Frame::none()
                                                            .fill(Color32::from_rgb(30, 41, 59))
                                                            .stroke(Stroke::new(1.0_f32, type_color))
                                                            .rounding(Rounding::same(999.0))
                                                            .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                                                            .show(ui, |ui| {
                                                                ui.label(RichText::new(&avatar_initials).size(10.0).strong().color(Color32::WHITE));
                                                            });

                                                        ui.add_space(6.0);
                                                        ui.vertical(|ui| {
                                                            ui.horizontal(|ui| {
                                                                ui.label(RichText::new(&entry.name).size(12.0).strong().color(p.text_primary));
                                                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                                    ui.label(RichText::new(&entry.time_str).size(9.0).color(p.text_muted));
                                                                });
                                                            });

                                                            ui.horizontal(|ui| {
                                                                ui.label(RichText::new(type_icon).size(9.5).color(type_color));
                                                                ui.label(RichText::new(format!("• {}", entry.duration_str)).size(9.5).color(p.text_muted));
                                                            });

                                                            ui.label(RichText::new(&entry.number).size(9.5).monospace().color(p.text_secondary));
                                                        });

                                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                            let btn_dial = egui::Button::new(RichText::new(crate::lucide::PHONE).size(11.0).color(Color32::from_rgb(74, 222, 128)))
                                                                .fill(Color32::from_rgb(20, 45, 30))
                                                                .rounding(Rounding::same(6.0));
                                                            if ui.add(btn_dial).hover_tip("Load into dialer and call").clicked() {
                                                                self.adb_dialer_input = entry.number.clone();
                                                                action_call = Some(entry.number.clone());
                                                            }
                                                        });
                                                    });
                                                });
                                            ui.add_space(4.0);
                                        }
                                    });
                            }
                            });
                        });

                    ui.add_space(12.0);

                    // RIGHT COLUMN: Keypad & Dialer
                    Frame::none()
                        .fill(p.bg_card)
                        .rounding(Rounding::same(12.0))
                        .inner_margin(egui::Margin::symmetric(24.0, 18.0))
                        .show(ui, |ui| {
                            ui.set_width((right_w - 28.0).max(120.0));
                            ui.vertical_centered(|ui| {
                                ui.label(RichText::new("KEYPAD DIALER").size(10.5).monospace().strong().color(p.text_muted));
                                ui.add_space(8.0);

                                // Monospace Number Readout Display
                                Frame::none()
                                    .fill(Color32::from_rgb(12, 13, 20))
                                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(34, 38, 54)))
                                    .rounding(Rounding::same(10.0))
                                    .inner_margin(egui::Margin::symmetric(16.0, 12.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let display_digits = if self.adb_dialer_input.is_empty() {
                                                "Enter a phone number..."
                                            } else {
                                                &self.adb_dialer_input
                                            };
                                            let text_color = if self.adb_dialer_input.is_empty() {
                                                p.text_muted
                                            } else {
                                                Color32::WHITE
                                            };
                                            ui.label(RichText::new(display_digits).size(18.0).monospace().strong().color(text_color));

                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if !self.adb_dialer_input.is_empty() {
                                                    let btn_bs = egui::Button::new(RichText::new("⌫").size(14.0).color(p.text_secondary))
                                                        .fill(Color32::TRANSPARENT);
                                                    if ui.add(btn_bs).hover_tip("Backspace").clicked() {
                                                        self.adb_dialer_input.pop();
                                                    }

                                                    let btn_clear = egui::Button::new(RichText::new("✕").size(11.0).color(p.text_muted))
                                                        .fill(Color32::TRANSPARENT);
                                                    if ui.add(btn_clear).hover_tip("Clear all").clicked() {
                                                        self.adb_dialer_input.clear();
                                                    }
                                                }
                                            });
                                        });
                                    });

                                ui.add_space(16.0);

                                // 3x4 Telephone Keypad Matrix
                                let dial_keys = [
                                    ("1", ""),
                                    ("2", "ABC"),
                                    ("3", "DEF"),
                                    ("4", "GHI"),
                                    ("5", "JKL"),
                                    ("6", "MNO"),
                                    ("7", "PQRS"),
                                    ("8", "TUV"),
                                    ("9", "WXYZ"),
                                    ("*", ""),
                                    ("0", "+"),
                                    ("#", ""),
                                ];

                                for row in dial_keys.chunks(3) {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(10.0, 0.0);
                                        for &(num, letters) in row {
                                            let (rect, response) = ui.allocate_exact_size(Vec2::new(76.0, 60.0), egui::Sense::click());
                                            let fill = if response.is_pointer_button_down_on() {
                                                Color32::from_rgb(54, 58, 78)
                                            } else if response.hovered() {
                                                Color32::from_rgb(39, 43, 61)
                                            } else {
                                                Color32::from_rgb(27, 30, 43)
                                            };
                                            ui.painter().rect_filled(rect, Rounding::same(14.0), fill);
                                            ui.painter().rect_stroke(
                                                rect,
                                                Rounding::same(14.0),
                                                Stroke::new(1.0_f32, Color32::from_rgb(48, 53, 73)),
                                            );
                                            let center = rect.center();
                                            ui.painter().text(
                                                center - egui::vec2(0.0, if letters.is_empty() { 0.0 } else { 7.0 }),
                                                Align2::CENTER_CENTER,
                                                num,
                                                egui::FontId::proportional(19.0),
                                                Color32::WHITE,
                                            );
                                            if !letters.is_empty() {
                                                ui.painter().text(
                                                    center + egui::vec2(0.0, 13.0),
                                                    Align2::CENTER_CENTER,
                                                    letters,
                                                    egui::FontId::proportional(8.5),
                                                    p.text_muted,
                                                );
                                            }
                                            if response.clicked() {
                                                self.adb_dialer_input.push_str(num);
                                            }
                                        }
                                    });
                                    ui.add_space(10.0);
                                }

                                ui.add_space(14.0);

                                // Call and Hangup Action Row
                                ui.horizontal(|ui| {
                                    let btn_call = egui::Button::new(RichText::new(format!("{} Call", crate::lucide::PHONE)).size(13.0).strong().color(Color32::WHITE))
                                        .fill(Color32::from_rgb(22, 163, 74))
                                        .rounding(Rounding::same(999.0))
                                        .min_size(Vec2::new(130.0, 38.0));
                                    if ui.add(btn_call).hover_tip("Initiate call via Android device").clicked() {
                                        if !self.adb_dialer_input.is_empty() {
                                            action_call = Some(self.adb_dialer_input.clone());
                                        }
                                    }

                                    ui.add_space(12.0);

                                    let btn_hangup = egui::Button::new(RichText::new("☎ End Call").size(13.0).strong().color(Color32::WHITE))
                                        .fill(Color32::from_rgb(220, 38, 38))
                                        .rounding(Rounding::same(999.0))
                                        .min_size(Vec2::new(110.0, 38.0));
                                    if ui.add(btn_hangup).hover_tip("End active call (KEYCODE_ENDCALL)").clicked() {
                                        action_hangup = true;
                                    }
                                });

                                ui.add_space(14.0);

                                // Speed Dial Presets
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Presets:").size(10.0).color(p.text_muted));
                                    for &(label, number) in &[("Emergency (911)", "911"), ("Voicemail", "*86"), ("Service", "611")] {
                                        let btn = egui::Button::new(RichText::new(label).size(9.5).color(p.text_secondary))
                                            .fill(p.bg_button)
                                            .rounding(Rounding::same(6.0));
                                        if ui.add(btn).clicked() {
                                            self.adb_quick_call_number = number.to_string();
                                            self.adb_dialer_input = number.to_string();
                                        }
                                    }
                                });
                            });
                        });
                });
            });

        if let Some(num) = action_call {
            match crate::adb::start_phone_call(Some(&serial), &num) {
                Ok(_) => {
                    self.adb_status_msg = Some((format!("Calling {}...", num), false, Instant::now()));
                    self.adb_call_logs = crate::adb::get_call_logs(Some(&serial));
                }
                Err(e) => {
                    self.adb_status_msg = Some((format!("Call failed: {}", e), true, Instant::now()));
                }
            }
        }

        if action_hangup {
            let _ = crate::adb::end_phone_call(Some(&serial));
            self.adb_status_msg = Some(("Call ended".to_string(), false, Instant::now()));
        }
    }
}
