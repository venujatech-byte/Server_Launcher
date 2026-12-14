#[allow(dead_code)]
impl LauncherApp {
    // ─────────────────────────────────────────────────────────────────────────
    // TAB 3: CLIPBOARD SYNC & SHARE
    // ─────────────────────────────────────────────────────────────────────────
    fn render_adb_clipboard_tab(&mut self, ui: &mut Ui, adb_dev: &crate::config::AdbDeviceConfig) {
        let p = self.palette();
        let serial = adb_dev.serial.clone();

        ScrollArea::vertical()
            .id_salt("adb_clipboard_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                ui.columns(2, |cols| {
                    // Left Col: Fetch from Device Clipboard
                    Frame::none().fill(p.bg_card).rounding(Rounding::same(12.0)).inner_margin(egui::Margin::symmetric(16.0, 14.0)).show(&mut cols[0], |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::lucide::CLIPBOARD).size(14.0).color(p.accent));
                            ui.label(RichText::new("ANDROID DEVICE CLIPBOARD").size(10.5).monospace().strong().color(p.text_primary));
                        });
                        ui.add_space(6.0);
                        ui.label(RichText::new("Inspect and pull text currently copied on your Android device.").size(10.0).color(p.text_muted));
                        ui.add_space(8.0);

                        let cached = self.adb_clipboard_cache.entry(serial.clone()).or_default();
                        ui.add(egui::TextEdit::multiline(cached).desired_rows(8).desired_width(ui.available_width()).hint_text("Device clipboard is empty or unqueried"));

                        ui.add_space(10.0);

                        ui.horizontal(|ui| {
                            let btn_get = egui::Button::new(RichText::new(format!("{} Fetch Clipboard", crate::lucide::REFRESH_CW)).size(11.0).color(p.text_primary))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0));
                            if ui.add(btn_get).clicked() {
                                match crate::adb::get_clipboard(&serial) {
                                    Ok(txt) => {
                                        self.adb_clipboard_cache.insert(serial.clone(), txt);
                                        self.adb_status_msg = Some(("Clipboard fetched".to_string(), false, Instant::now()));
                                    }
                                    Err(e) => {
                                        self.adb_status_msg = Some((format!("Fetch clipboard error: {}", e), true, Instant::now()));
                                    }
                                }
                            }

                            let btn_copy = egui::Button::new(RichText::new(format!("{} Copy to PC", crate::lucide::COPY)).size(11.0).color(p.text_primary))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0));
                            if ui.add(btn_copy).clicked() {
                                if let Some(txt) = self.adb_clipboard_cache.get(&serial) {
                                    ui.output_mut(|o| o.copied_text = txt.clone());
                                    self.adb_status_msg = Some(("Copied to PC clipboard".to_string(), false, Instant::now()));
                                }
                            }
                        });
                    });

                    // Right Col: Send to Device Clipboard
                    Frame::none().fill(p.bg_card).rounding(Rounding::same(12.0)).inner_margin(egui::Margin::symmetric(16.0, 14.0)).show(&mut cols[1], |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::lucide::UPLOAD).size(14.0).color(Color32::from_rgb(56, 189, 248)));
                            ui.label(RichText::new("SEND TEXT TO ANDROID CLIPBOARD").size(10.5).monospace().strong().color(p.text_primary));
                        });
                        ui.add_space(6.0);
                        ui.label(RichText::new("Paste or type text on PC and inject directly into Android clipboard.").size(10.0).color(p.text_muted));
                        ui.add_space(8.0);

                        ui.add(egui::TextEdit::multiline(&mut self.adb_clipboard_send_text).desired_rows(8).desired_width(ui.available_width()).hint_text("Enter text to send to device clipboard..."));

                        ui.add_space(10.0);

                        ui.horizontal(|ui| {
                            let btn_send = egui::Button::new(RichText::new("Send to Device Clipboard").size(11.0).strong().color(Color32::WHITE))
                                .fill(p.accent)
                                .rounding(Rounding::same(6.0));
                            if ui.add(btn_send).clicked() {
                                let txt = self.adb_clipboard_send_text.clone();
                                if !txt.is_empty() {
                                    let _ = crate::adb::set_clipboard(&serial, &txt);
                                    self.adb_status_msg = Some(("Sent to Android clipboard".to_string(), false, Instant::now()));
                                }
                            }

                            let btn_clear = egui::Button::new(RichText::new("Clear").size(11.0).color(p.text_muted))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0));
                            if ui.add(btn_clear).clicked() {
                                self.adb_clipboard_send_text.clear();
                            }
                        });
                    });
                });
            });
    }
}
