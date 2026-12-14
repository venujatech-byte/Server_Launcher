#[allow(dead_code)]
impl LauncherApp {
    // ─────────────────────────────────────────────────────────────────────────
    // TAB 4: INTERACTIVE SHELL TERMINAL
    // ─────────────────────────────────────────────────────────────────────────
    fn render_adb_terminal_tab(&mut self, ui: &mut Ui, adb_dev: &crate::config::AdbDeviceConfig) {
        let p = self.palette();
        let serial = adb_dev.serial.clone();

        ui.vertical(|ui| {
            // Presets row
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Presets:").size(10.5).color(p.text_muted));

                let presets = [
                    ("Logcat (Latest 100)", "logcat -d -t 100"),
                    ("Kernel dmesg", "dmesg | tail -n 50"),
                    ("Dumpsys Battery", "dumpsys battery"),
                    ("Top Processes", "top -m 10 -n 1"),
                    ("IP Addr", "ip addr show"),
                    ("Getprop", "getprop"),
                ];

                for (label, cmd) in presets {
                    let btn = egui::Button::new(RichText::new(label).size(10.0).color(p.text_secondary))
                        .fill(p.bg_button)
                        .rounding(Rounding::same(4.0));
                    if ui.add(btn).clicked() {
                        match crate::adb::adb_cmd(Some(&serial), &["shell", cmd]) {
                            Ok(out) => self.adb_shell_history.push((cmd.to_string(), out, false)),
                            Err(e) => self.adb_shell_history.push((cmd.to_string(), e, true)),
                        }
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let btn_clear = egui::Button::new(RichText::new("Clear Output").size(10.0).color(p.text_muted))
                        .fill(p.bg_button)
                        .rounding(Rounding::same(4.0));
                    if ui.add(btn_clear).clicked() {
                        self.adb_shell_history.clear();
                    }

                    let btn_ext = egui::Button::new(RichText::new(format!("{} External Shell", crate::lucide::EXTERNAL_LINK)).size(10.0).color(Color32::from_rgb(56, 189, 248)))
                        .fill(p.bg_button)
                        .rounding(Rounding::same(4.0));
                    if ui.add(btn_ext).hover_tip("Open interactive ADB shell session in system terminal emulator").clicked() {
                        match crate::adb::launch_external_adb_terminal(&serial) {
                            Ok(_) => self.adb_status_msg = Some(("External ADB terminal opened".to_string(), false, Instant::now())),
                            Err(e) => self.adb_status_msg = Some((format!("Terminal error: {}", e), true, Instant::now())),
                        }
                    }
                });
            });

            ui.add_space(6.0);

            // Terminal Output Well
            let total_h = (ui.available_height() - 42.0).max(100.0);
            Frame::none()
                .fill(Color32::from_rgb(10, 11, 16))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(26, 28, 40)))
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                .show(ui, |ui| {
                    ui.set_height(total_h);
                    ScrollArea::vertical()
                        .id_salt("adb_shell_history_scroll")
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            if self.adb_shell_history.is_empty() {
                                ui.label(RichText::new(format!("Connected to Android Shell: {}\nType command below or click a preset.", serial))
                                    .size(10.5).monospace().color(p.text_muted));
                            } else {
                                for (cmd, out, is_err) in &self.adb_shell_history {
                                    ui.label(RichText::new(format!("$ {}", cmd)).size(11.0).monospace().strong().color(Color32::from_rgb(56, 189, 248)));
                                    let col = if *is_err { Color32::from_rgb(248, 113, 113) } else { Color32::from_rgb(226, 232, 240) };
                                    ui.label(RichText::new(out).size(10.0).monospace().color(col));
                                    ui.add_space(4.0);
                                }
                            }
                        });
                });

            ui.add_space(6.0);

            // Command input row
            ui.horizontal(|ui| {
                ui.label(RichText::new("$").size(12.0).monospace().strong().color(Color32::from_rgb(56, 189, 248)));
                let enter = ui.add(egui::TextEdit::singleline(&mut self.adb_shell_cmd_input)
                    .hint_text("Enter Android shell command (e.g. ls -la /sdcard)...")
                    .desired_width(ui.available_width() - 80.0));

                let btn_run = egui::Button::new(RichText::new("Run").size(11.0).strong().color(Color32::WHITE))
                    .fill(p.accent)
                    .rounding(Rounding::same(6.0));

                if (enter.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) || ui.add(btn_run).clicked() {
                    let cmd = self.adb_shell_cmd_input.trim().to_string();
                    if !cmd.is_empty() {
                        match crate::adb::adb_cmd(Some(&serial), &["shell", &cmd]) {
                            Ok(out) => self.adb_shell_history.push((cmd, out, false)),
                            Err(e) => self.adb_shell_history.push((cmd, e, true)),
                        }
                        self.adb_shell_cmd_input.clear();
                    }
                }
            });
        });
    }
}
