#[allow(dead_code)]
impl LauncherApp {
    // TAB 3: PHONE LINK MESSAGES (SMS) THREADS & COMPOSER
    // ═════════════════════════════════════════════════════════════════════════
    fn render_adb_messages_tab(&mut self, ui: &mut Ui, adb_dev: &crate::config::AdbDeviceConfig) {
        let p = self.palette();
        let serial = adb_dev.serial.clone();

        if self.adb_queries_loaded.insert("messages".to_string()) {
            self.adb_sms_messages = crate::adb::get_sms_messages(Some(&serial));
        }

        let mut action_send_msg: Option<(String, String)> = None;
        let mut action_switch_to_call: Option<String> = None;

        ScrollArea::vertical()
            .id_salt("adb_messages_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let avail_w = ui.available_width();
                let left_w = 320.0_f32.min(avail_w * 0.45);
                let right_w = (avail_w - left_w - 12.0).max(0.0);
                ui.horizontal_top(|ui| {
                    // LEFT COLUMN: Conversation Threads List (320px)
                    Frame::none()
                        .fill(p.bg_card)
                        .rounding(Rounding::same(12.0))
                        .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                        .show(ui, |ui| {
                            ui.set_width((left_w - 28.0).max(120.0));
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                ui.label(RichText::new(crate::lucide::MESSAGE_SQUARE).size(15.0).color(Color32::from_rgb(56, 189, 248)));
                                ui.label(RichText::new("Messages").size(15.0).strong().color(p.text_primary));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let btn_refresh = egui::Button::new(RichText::new(crate::lucide::REFRESH_CW).size(12.0).color(p.text_muted))
                                        .fill(p.bg_button)
                                        .rounding(Rounding::same(6.0));
                                    if ui.add(btn_refresh).hover_tip("Refresh SMS messages").clicked() {
                                        self.adb_sms_messages = crate::adb::get_sms_messages(Some(&serial));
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
                                            egui::TextEdit::singleline(&mut self.adb_sms_search)
                                                .hint_text("Search messages...")
                                                .frame(false)
                                                .desired_width(ui.available_width()),
                                        );
                                    });
                                });

                            ui.add_space(10.0);

                            // Group messages by contact
                            let mut contacts: Vec<String> = Vec::new();
                            for msg in &self.adb_sms_messages {
                                if !contacts.contains(&msg.contact_name) {
                                    contacts.push(msg.contact_name.clone());
                                }
                            }

                            if self.adb_sms_selected_contact.is_none() && !contacts.is_empty() {
                                self.adb_sms_selected_contact = Some(contacts[0].clone());
                            }

                            let query = self.adb_sms_search.to_lowercase();

                            ScrollArea::vertical()
                                .id_salt("adb_sms_contacts_scroll")
                                .max_height(560.0)
                                .show(ui, |ui| {
                                    for contact in &contacts {
                                        if !query.is_empty() && !contact.to_lowercase().contains(&query) {
                                            continue;
                                        }

                                        let is_selected = self.adb_sms_selected_contact.as_deref() == Some(contact);
                                        let last_msg = self.adb_sms_messages.iter().rev().find(|m| &m.contact_name == contact);
                                        let last_snippet = last_msg.map(|m| m.text.as_str()).unwrap_or("");
                                        let last_time = last_msg.map(|m| m.time_str.as_str()).unwrap_or("");
                                        let has_incoming = last_msg.map(|m| !m.is_outgoing).unwrap_or(false);

                                        let card_bg = if is_selected {
                                            Color32::from_rgb(30, 36, 56)
                                        } else {
                                            Color32::from_rgb(18, 20, 29)
                                        };
                                        let border_col = if is_selected {
                                            Color32::from_rgb(56, 189, 248)
                                        } else {
                                            Color32::from_rgb(28, 30, 42)
                                        };

                                        let card_resp = Frame::none()
                                            .fill(card_bg)
                                            .stroke(Stroke::new(1.0_f32, border_col))
                                            .rounding(Rounding::same(10.0))
                                            .inner_margin(egui::Margin::symmetric(10.0, 9.0))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    let initials: String = contact
                                                        .split_whitespace()
                                                        .filter_map(|w| w.chars().next())
                                                        .take(2)
                                                        .collect();
                                                    let avatar_initials = if initials.is_empty() { "U".to_string() } else { initials.to_uppercase() };

                                                    Frame::none()
                                                        .fill(Color32::from_rgb(79, 70, 229))
                                                        .rounding(Rounding::same(999.0))
                                                        .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                                                        .show(ui, |ui| {
                                                            ui.label(RichText::new(&avatar_initials).size(10.0).strong().color(Color32::WHITE));
                                                        });

                                                    ui.add_space(8.0);
                                                    ui.vertical(|ui| {
                                                        ui.horizontal(|ui| {
                                                            ui.label(RichText::new(contact).size(12.0).strong().color(p.text_primary));
                                                            if has_incoming {
                                                                ui.label(RichText::new("●").size(8.0).color(Color32::from_rgb(56, 189, 248)));
                                                            }
                                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                                ui.label(RichText::new(last_time).size(9.5).color(p.text_muted));
                                                            });
                                                        });
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(last_snippet)
                                                                    .size(10.0)
                                                                    .color(p.text_secondary),
                                                            )
                                                            .truncate(),
                                                        );
                                                    });
                                                });
                                            });

                                        if card_resp.response.interact(egui::Sense::click()).clicked() {
                                            self.adb_sms_selected_contact = Some(contact.clone());
                                        }
                                        ui.add_space(4.0);
                                    }
                                });
                            });
                        });

                    ui.add_space(12.0);

                    // RIGHT COLUMN: Active Chat Thread View & Composer
                    Frame::none()
                        .fill(p.bg_card)
                        .rounding(Rounding::same(12.0))
                        .inner_margin(egui::Margin::symmetric(16.0, 14.0))
                        .show(ui, |ui| {
                            ui.set_width((right_w - 32.0).max(120.0));
                            ui.vertical(|ui| {
                            let sel_contact = self.adb_sms_selected_contact.clone().unwrap_or_default();
                            let thread_msgs: Vec<&crate::adb::AdbSmsMessage> = self
                                .adb_sms_messages
                                .iter()
                                .filter(|m| m.contact_name == sel_contact || m.address == sel_contact)
                                .collect();

                            let contact_phone = thread_msgs.first().map(|m| m.address.clone()).unwrap_or_else(|| sel_contact.clone());

                            // Chat Header Bar
                            ui.horizontal(|ui| {
                                let initials: String = sel_contact
                                    .split_whitespace()
                                    .filter_map(|w| w.chars().next())
                                    .take(2)
                                    .collect();
                                let avatar_initials = if initials.is_empty() { "U".to_string() } else { initials.to_uppercase() };

                                Frame::none()
                                    .fill(Color32::from_rgb(56, 189, 248))
                                    .rounding(Rounding::same(999.0))
                                    .inner_margin(egui::Margin::symmetric(9.0, 7.0))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(&avatar_initials).size(11.0).strong().color(Color32::from_rgb(10, 15, 25)));
                                    });

                                ui.add_space(6.0);
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&sel_contact).size(14.0).strong().color(p.text_primary));
                                    ui.label(RichText::new(&contact_phone).size(10.0).monospace().color(p.text_secondary));
                                });

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let btn_call = egui::Button::new(RichText::new(format!("{} Call", crate::lucide::PHONE)).size(11.0).strong().color(Color32::WHITE))
                                        .fill(Color32::from_rgb(22, 163, 74))
                                        .rounding(Rounding::same(6.0))
                                        .min_size(Vec2::new(75.0, 28.0));
                                    if ui.add(btn_call).hover_tip(format!("Call {}", sel_contact)).clicked() {
                                        action_switch_to_call = Some(contact_phone.clone());
                                    }
                                });
                            });

                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(10.0);

                            // Chat Message Bubbles Stream
                            ScrollArea::vertical()
                                .id_salt("adb_sms_bubbles_scroll")
                                .max_height(450.0)
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 10.0);
                                    for msg in thread_msgs {
                                        if msg.is_outgoing {
                                            ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                                                Frame::none()
                                                    .fill(Color32::from_rgb(79, 70, 229))
                                                    .rounding(Rounding {
                                                        nw: 14.0,
                                                        ne: 14.0,
                                                        se: 2.0,
                                                        sw: 14.0,
                                                    })
                                                    .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                                                    .show(ui, |ui| {
                                                        ui.vertical(|ui| {
                                                            ui.label(RichText::new(&msg.text).size(11.5).color(Color32::WHITE));
                                                            ui.add_space(2.0);
                                                            ui.horizontal(|ui| {
                                                                ui.label(RichText::new(format!("{} ✓✓", msg.time_str)).size(9.0).color(Color32::from_rgb(199, 210, 254)));
                                                            });
                                                        });
                                                    });
                                            });
                                        } else {
                                            ui.with_layout(Layout::left_to_right(Align::TOP), |ui| {
                                                Frame::none()
                                                    .fill(Color32::from_rgb(24, 26, 38))
                                                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(38, 42, 60)))
                                                    .rounding(Rounding {
                                                        nw: 14.0,
                                                        ne: 14.0,
                                                        se: 14.0,
                                                        sw: 2.0,
                                                    })
                                                    .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                                                    .show(ui, |ui| {
                                                        ui.vertical(|ui| {
                                                            ui.label(RichText::new(&msg.text).size(11.5).color(Color32::from_rgb(241, 245, 249)));
                                                            ui.add_space(2.0);
                                                            ui.label(RichText::new(&msg.time_str).size(9.0).color(p.text_muted));
                                                        });
                                                    });
                                            });
                                        }
                                    }
                                });

                            ui.add_space(10.0);
                            ui.separator();
                            ui.add_space(8.0);

                            // Message Composer Bar
                            ui.horizontal(|ui| {
                                let edit_resp = ui.add(
                                    egui::TextEdit::singleline(&mut self.adb_sms_input)
                                        .hint_text("Enter a message...")
                                        .desired_width(ui.available_width() - 85.0),
                                );

                                let enter_pressed = edit_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

                                let btn_send = egui::Button::new(RichText::new(format!("{} Send", crate::lucide::SEND)).size(11.0).strong().color(Color32::WHITE))
                                    .fill(Color32::from_rgb(79, 70, 229))
                                    .rounding(Rounding::same(8.0))
                                    .min_size(Vec2::new(75.0, 30.0));

                                if (ui.add(btn_send).clicked() || enter_pressed) && !self.adb_sms_input.trim().is_empty() {
                                    let text = self.adb_sms_input.trim().to_string();
                                    action_send_msg = Some((contact_phone.clone(), text));
                                    self.adb_sms_input.clear();
                                }
                            });
                            });
                        });
                });
            });

        if let Some((phone, text)) = action_send_msg {
            match crate::adb::send_sms(Some(&serial), &phone, &text) {
                Ok(_) => {
                    self.adb_sms_messages = crate::adb::get_sms_messages(Some(&serial));
                    self.adb_status_msg = Some(("SMS request opened on device".to_string(), false, Instant::now()));
                }
                Err(e) => self.adb_status_msg = Some((format!("SMS failed: {e}"), true, Instant::now())),
            }
        }

        if let Some(number) = action_switch_to_call {
            self.adb_dialer_input = number;
            self.adb_active_subtab = AdbSubTab::Calls;
        }
    }
}
