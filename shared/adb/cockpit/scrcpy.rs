#[allow(dead_code)]
impl LauncherApp {
    pub fn is_scrcpy_active(&mut self, serial: &str) -> bool {
        match self.adb_scrcpy_children.get_mut(serial).map(std::process::Child::try_wait) {
            Some(Ok(None) | Err(_)) => true,
            Some(Ok(Some(_))) => {
                self.adb_scrcpy_children.remove(serial);
                false
            }
            None => false,
        }
    }

    pub fn launch_scrcpy_for_device(&mut self, serial: &str) {
        if self.is_scrcpy_active(serial) {
            if let Some(child) = self.adb_scrcpy_children.get_mut(serial) {
                match child.kill().and_then(|()| child.wait()) {
                    Ok(_) => {
                        self.adb_scrcpy_children.remove(serial);
                        self.adb_status_msg = Some(("Stopped scrcpy mirror".into(), false, Instant::now()));
                    }
                    Err(error) => {
                        self.adb_status_msg = Some((format!("Could not stop scrcpy: {error}"), true, Instant::now()));
                    }
                }
            }
        } else {
            match crate::adb::launch_scrcpy(
                serial,
                self.adb_scrcpy_stay_awake,
                self.adb_scrcpy_screen_off,
                self.adb_scrcpy_no_audio,
                Some(self.adb_scrcpy_max_fps),
                Some(self.adb_scrcpy_bitrate_mbps),
            ) {
                Ok(child) => {
                    let pid = child.id();
                    self.adb_scrcpy_children.insert(serial.to_string(), child);
                    self.adb_status_msg = Some((format!("scrcpy window launched (PID {})", pid), false, Instant::now()));
                }
                Err(e) => {
                    self.adb_status_msg = Some((format!("scrcpy error: {}", e), true, Instant::now()));
                }
            }
        }
    }

    fn render_adb_scrcpy_panel(&mut self, ui: &mut Ui, serial: &str) {
        let p = self.palette();
        let is_running = self.is_scrcpy_active(serial);
        let mut toggle_scrcpy = false;

        ScrollArea::vertical()
            .id_salt("adb_scrcpy_dashboard_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                // 1. Status & Launcher Banner
                Frame::none()
                    .fill(p.bg_card)
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(18.0, 16.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            Frame::none()
                                .fill(Color32::from_rgb(14, 40, 58))
                                .rounding(Rounding::same(10.0))
                                .inner_margin(egui::Margin::symmetric(14.0, 14.0))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(crate::lucide::SCREEN_SHARE).size(26.0).color(Color32::from_rgb(56, 189, 248)));
                                });

                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Real-time Screen Mirroring & Control (scrcpy)").size(15.0).strong().color(p.text_primary));
                                    if is_running {
                                        let pid = self.adb_scrcpy_children.get(serial).map_or(0, std::process::Child::id);
                                        Frame::none()
                                            .fill(Color32::from_rgb(22, 101, 52))
                                            .rounding(Rounding::same(999.0))
                                            .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                                            .show(ui, |ui| {
                                                ui.label(RichText::new(format!("● LIVE (PID {})", pid)).size(9.5).monospace().color(Color32::from_rgb(187, 247, 208)));
                                            });
                                    } else {
                                        Frame::none()
                                            .fill(Color32::from_rgb(31, 41, 55))
                                            .rounding(Rounding::same(999.0))
                                            .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                                            .show(ui, |ui| {
                                                ui.label(RichText::new("○ INACTIVE").size(9.5).monospace().color(p.text_muted));
                                            });
                                    }
                                });
                                ui.add_space(2.0);
                                ui.label(RichText::new("Hardware-accelerated ultra-low latency (<35ms), 60–120 FPS external window with keyboard/mouse forwarding and audio streaming.")
                                    .size(11.0).color(p.text_muted));
                            });

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if is_running {
                                    let btn_stop = egui::Button::new(RichText::new(format!("{} Stop Mirroring", crate::lucide::SQUARE)).size(12.0).strong().color(Color32::WHITE))
                                        .fill(p.danger)
                                        .rounding(Rounding::same(8.0))
                                        .min_size(Vec2::new(140.0, 34.0));
                                    if ui.add(btn_stop).clicked() {
                                        toggle_scrcpy = true;
                                    }
                                } else {
                                    let btn_start = egui::Button::new(RichText::new(format!("{} Launch Screen Mirror", crate::lucide::PLAY)).size(12.0).strong().color(Color32::WHITE))
                                        .fill(Color32::from_rgb(2, 132, 199))
                                        .rounding(Rounding::same(8.0))
                                        .min_size(Vec2::new(170.0, 34.0));
                                    if ui.add(btn_start).clicked() {
                                        toggle_scrcpy = true;
                                    }
                                }
                            });
                        });
                    });

                ui.add_space(12.0);

                // 2. Stream & Display Parameters Card
                Frame::none()
                    .fill(p.bg_card)
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(16.0, 14.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new("STREAM & DISPLAY PARAMETERS").size(10.5).monospace().strong().color(p.text_secondary));
                        ui.add_space(10.0);

                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.adb_scrcpy_stay_awake, "Stay Awake on Host Power (--stay-awake)");
                            ui.add_space(16.0);
                            ui.checkbox(&mut self.adb_scrcpy_screen_off, "Turn Off Physical Device Screen (--turn-screen-off)");
                            ui.add_space(16.0);
                            ui.checkbox(&mut self.adb_scrcpy_no_audio, "Mute Audio Forwarding (--no-audio)");
                        });

                        ui.add_space(12.0);

                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Target Bitrate:").size(11.0).color(p.text_secondary));
                            ui.add(egui::Slider::new(&mut self.adb_scrcpy_bitrate_mbps, 2..=32).text("Mbps").step_by(2.0));

                            ui.add_space(20.0);

                            ui.label(RichText::new("Max Framerate:").size(11.0).color(p.text_secondary));
                            ui.add(egui::Slider::new(&mut self.adb_scrcpy_max_fps, 30..=120).text("FPS").step_by(10.0));
                        });
                    });

                ui.add_space(12.0);

                // 3. scrcpy Keyboard Shortcuts & Controls Card
                Frame::none()
                    .fill(p.bg_card)
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(16.0, 14.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new("SCRCPY KEYBOARD SHORTCUTS (MOD = Alt or Super)").size(10.5).monospace().strong().color(p.text_secondary));
                        ui.add_space(10.0);

                        let shortcuts = [
                            ("MOD + f", "Toggle Fullscreen mode"),
                            ("MOD + h", "Press Home button"),
                            ("MOD + b", "Press Back button"),
                            ("MOD + s", "Open App Switcher (Recents)"),
                            ("MOD + p", "Power on / off screen"),
                            ("MOD + Up / Down", "Increase / decrease volume"),
                            ("MOD + c / v", "Copy / Paste to or from device clipboard"),
                            ("Drag & Drop .apk", "Directly install APK on device"),
                        ];

                        ui.columns(2, |cols| {
                            for (i, (key, desc)) in shortcuts.iter().enumerate() {
                                let target_col = &mut cols[i % 2];
                                target_col.horizontal(|ui| {
                                    Frame::none()
                                        .fill(Color32::from_rgb(24, 28, 40))
                                        .rounding(Rounding::same(4.0))
                                        .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                                        .show(ui, |ui| {
                                            ui.label(RichText::new(*key).size(10.0).monospace().strong().color(Color32::from_rgb(56, 189, 248)));
                                        });
                                    ui.label(RichText::new(*desc).size(10.5).color(p.text_muted));
                                });
                                target_col.add_space(6.0);
                            }
                        });
                    });
            });

        if toggle_scrcpy {
            self.launch_scrcpy_for_device(serial);
        }
    }
}
