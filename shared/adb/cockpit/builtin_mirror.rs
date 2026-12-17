#[allow(dead_code)]
impl LauncherApp {
    pub fn start_builtin_mirror(&mut self, serial: &str) {
        if self.adb_mirror_active {
            return;
        }
        self.adb_mirror_active = true;
        let (frame_tx, frame_rx) = std::sync::mpsc::sync_channel(1);
        let (stop_tx, stop_rx) = std::sync::mpsc::channel();
        self.adb_mirror_frame_rx = Some(frame_rx);
        self.adb_mirror_stop_tx = Some(stop_tx);

        let ser = serial.to_string();
        launcher_core::runtime_work::spawn(move || {
            while stop_rx.try_recv().is_err() {
                let frame_start = Instant::now();
                match crate::adb::capture_screen_raw(&ser) {
                    Ok(bytes) => {
                        if let Ok(img) = image::load_from_memory(&bytes) {
                            let rgba = img.to_rgba8();
                            let (w, h) = (rgba.width() as usize, rgba.height() as usize);
                            match frame_tx.try_send((rgba.into_raw(), w, h)) {
                                Ok(()) | Err(std::sync::mpsc::TrySendError::Full(_)) => {}
                                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => break,
                            }
                        }
                    }
                    Err(_) => {
                        std::thread::sleep(std::time::Duration::from_millis(250));
                    }
                }
                let elapsed = frame_start.elapsed();
                let min_wait = std::time::Duration::from_millis(100);
                if elapsed < min_wait {
                    std::thread::sleep(min_wait - elapsed);
                }
            }
        });
    }

    pub fn stop_builtin_mirror(&mut self) {
        if let Some(stop_tx) = self.adb_mirror_stop_tx.take() {
            let _ = stop_tx.send(());
        }
        self.adb_mirror_active = false;
        self.adb_mirror_frame_rx = None;
        self.adb_mirror_drag_start = None;
    }

    fn render_adb_builtin_mirror(&mut self, ui: &mut Ui, serial: &str) {
        let p = self.palette();

        // 1. Repaint trigger for real-time video stream
        if self.adb_mirror_active {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }

        // 2. Poll incoming frames from background screencap worker
        if let Some(ref rx) = self.adb_mirror_frame_rx {
            let mut latest_frame = None;
            while let Ok(frame) = rx.try_recv() {
                latest_frame = Some(frame);
            }
            if let Some((raw_bytes, w, h)) = latest_frame {
                self.adb_mirror_device_res = (w, h);
                let color_img = egui::ColorImage::from_rgba_unmultiplied([w, h], &raw_bytes);
                if let Some(ref mut tex) = self.adb_mirror_texture {
                    tex.set(color_img, egui::TextureOptions::LINEAR);
                } else {
                    self.adb_mirror_texture = Some(ui.ctx().load_texture("adb_mirror_screen", color_img, egui::TextureOptions::LINEAR));
                }
                let now = Instant::now();
                if let Some(last) = self.adb_mirror_last_frame_time {
                    let delta = (now - last).as_secs_f32();
                    if delta > 0.001 {
                        let cur_fps = 1.0 / delta;
                        self.adb_mirror_fps = self.adb_mirror_fps * 0.7 + cur_fps * 0.3;
                    }
                }
                self.adb_mirror_last_frame_time = Some(now);
            }
        }

        // 3. Auto-start mirror on first tab entry if not active
        if !self.adb_mirror_active && self.adb_mirror_texture.is_none() {
            self.start_builtin_mirror(serial);
        }

        ui.vertical(|ui| {
            // Control Toolbar Bar
            Frame::none()
                .fill(p.bg_card)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        // Status indicator
                        if self.adb_mirror_active {
                            ui.label(RichText::new("● LIVE").size(11.0).strong().color(Color32::from_rgb(34, 197, 94)));
                            ui.label(RichText::new(format!("{:.1} FPS", self.adb_mirror_fps)).size(10.0).monospace().color(p.text_secondary));
                            ui.label(RichText::new(format!("{}×{}", self.adb_mirror_device_res.0, self.adb_mirror_device_res.1)).size(10.0).monospace().color(p.text_muted));
                        } else {
                            ui.label(RichText::new("○ PAUSED").size(11.0).color(p.text_muted));
                        }

                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(8.0);

                        // Quick text injection
                        ui.label(RichText::new(crate::lucide::KEYBOARD).size(12.0).color(p.text_muted));
                        let text_edit = ui.add(
                            egui::TextEdit::singleline(&mut self.adb_screenshare_text_input)
                                .hint_text("Type on device (press Enter)...")
                                .desired_width(170.0),
                        );
                        let enter_hit = text_edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let btn_send = egui::Button::new(RichText::new("Send").size(10.5).color(p.text_primary))
                            .fill(p.bg_button)
                            .rounding(Rounding::same(4.0));
                        if (enter_hit || ui.add(btn_send).clicked()) && !self.adb_screenshare_text_input.trim().is_empty() {
                            let text = self.adb_screenshare_text_input.clone();
                            self.adb_screenshare_text_input.clear();
                            let ser = serial.to_string();
                            launcher_core::runtime_work::spawn(move || {
                                let _ = crate::adb::send_text(&ser, &text);
                            });
                        }

                        // Right-aligned toolbar actions
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            // Pop out to scrcpy
                            let btn_pop = egui::Button::new(RichText::new("⚡ Pop Out scrcpy").size(10.5).color(Color32::from_rgb(56, 189, 248)))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0));
                            if ui.add(btn_pop).hover_tip("Open external hardware-accelerated scrcpy window").clicked() {
                                self.launch_scrcpy_for_device(serial);
                            }

                            // Wake / Screen Lock toggle
                            let btn_wake = egui::Button::new(RichText::new(format!("{} Power / Wake", crate::lucide::POWER)).size(10.5).color(p.text_primary))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0));
                            if ui.add(btn_wake).hover_tip("Send Power keyevent to wake or sleep device").clicked() {
                                let ser = serial.to_string();
                                launcher_core::runtime_work::spawn(move || {
                                    let _ = crate::adb::wake_screen(Some(&ser));
                                });
                            }

                            // Screenshot button
                            let btn_shot = egui::Button::new(RichText::new(format!("{} Screenshot", crate::lucide::SAVE)).size(10.5).color(p.text_primary))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0));
                            if ui.add(btn_shot).hover_tip("Capture device screenshot and save to ~/Downloads").clicked() {
                                let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
                                let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                                let dest = std::path::PathBuf::from(home).join("Downloads").join(format!("screenshot_{}.png", ts));
                                match crate::adb::take_screenshot(serial, &dest) {
                                    Ok(_) => self.adb_status_msg = Some((format!("Screenshot saved to {}", dest.display()), false, Instant::now())),
                                    Err(e) => self.adb_status_msg = Some((format!("Screenshot failed: {}", e), true, Instant::now())),
                                }
                            }

                            // Pause / Resume toggle button
                            if self.adb_mirror_active {
                                let btn_pause = egui::Button::new(RichText::new(format!("{} Pause Stream", crate::lucide::PAUSE)).size(10.5).strong().color(Color32::WHITE))
                                    .fill(Color32::from_rgb(220, 38, 38))
                                    .rounding(Rounding::same(6.0));
                                if ui.add(btn_pause).clicked() {
                                    self.stop_builtin_mirror();
                                }
                            } else {
                                let btn_resume = egui::Button::new(RichText::new(format!("{} Resume Stream", crate::lucide::PLAY)).size(10.5).strong().color(Color32::WHITE))
                                    .fill(Color32::from_rgb(2, 132, 199))
                                    .rounding(Rounding::same(6.0));
                                if ui.add(btn_resume).clicked() {
                                    self.start_builtin_mirror(serial);
                                }
                            }
                        });
                    });
                });

            ui.add_space(6.0);

            // Centered Phone Display Mockup Bezel
            let (dw, dh) = self.adb_mirror_device_res;
            let aspect = if dh > 0 { (dw as f32) / (dh as f32) } else { 0.625 };
            let avail_h = (ui.available_height() - 54.0).clamp(240.0, 680.0);
            let screen_h = avail_h;
            let screen_w = screen_h * aspect;
            let bezel_pad_x = 10.0_f32;
            let bezel_pad_y = 10.0_f32;
            let total_bezel_w = screen_w + bezel_pad_x * 2.0;
            let total_bezel_h = screen_h + bezel_pad_y * 2.0 + 20.0;

            ui.horizontal(|ui| {
                let margin_x = (ui.available_width() - total_bezel_w).max(0.0) / 2.0;
                ui.add_space(margin_x);

                ui.vertical(|ui| {
                    // Outer phone chassis
                    let (bezel_rect, _) = ui.allocate_exact_size(Vec2::new(total_bezel_w, total_bezel_h), egui::Sense::hover());
                    ui.painter().rect(
                        bezel_rect,
                        Rounding::same(24.0),
                        Color32::from_rgb(14, 16, 23),
                        Stroke::new(1.5_f32, Color32::from_rgb(38, 44, 62)),
                    );

                    // Top phone speaker slit / camera punch hole
                    let speaker_w = 40.0_f32.min(screen_w * 0.25);
                    let speaker_rect = Rect::from_center_size(
                        pos2(bezel_rect.center().x, bezel_rect.min.y + 10.0),
                        Vec2::new(speaker_w, 4.0),
                    );
                    ui.painter().rect_filled(speaker_rect, Rounding::same(2.0), Color32::from_rgb(30, 34, 48));

                    // Screen area
                    let screen_rect = Rect::from_min_size(
                        pos2(bezel_rect.min.x + bezel_pad_x, bezel_rect.min.y + bezel_pad_y + 10.0),
                        Vec2::new(screen_w, screen_h),
                    );
                    ui.painter().rect_filled(screen_rect, Rounding::same(10.0), Color32::BLACK);

                    if let Some(ref tex) = self.adb_mirror_texture {
                        // Render texture directly inside screen_rect
                        ui.painter().image(
                            tex.id(),
                            screen_rect,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );

                        // Touch / tap & drag interactive handler
                        let screen_resp = ui.allocate_rect(screen_rect, egui::Sense::click_and_drag());
                        if screen_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }

                        if screen_resp.drag_started() {
                            self.adb_mirror_drag_start = screen_resp.interact_pointer_pos();
                        }

                        if screen_resp.drag_stopped() {
                            if let Some(start_p) = self.adb_mirror_drag_start.take() {
                                if let Some(end_p) = screen_resp.interact_pointer_pos() {
                                    let delta = end_p - start_p;
                                    let (dev_w, dev_h) = (self.adb_mirror_device_res.0 as f32, self.adb_mirror_device_res.1 as f32);
                                    let x1 = (((start_p.x - screen_rect.min.x) / screen_rect.width()) * dev_w).clamp(0.0, dev_w) as i32;
                                    let y1 = (((start_p.y - screen_rect.min.y) / screen_rect.height()) * dev_h).clamp(0.0, dev_h) as i32;
                                    let x2 = (((end_p.x - screen_rect.min.x) / screen_rect.width()) * dev_w).clamp(0.0, dev_w) as i32;
                                    let y2 = (((end_p.y - screen_rect.min.y) / screen_rect.height()) * dev_h).clamp(0.0, dev_h) as i32;
                                    let ser = serial.to_string();
                                    if delta.length() > 8.0 {
                                        launcher_core::runtime_work::spawn(move || {
                                            let _ = crate::adb::send_swipe(&ser, x1, y1, x2, y2, 220);
                                        });
                                    } else {
                                        launcher_core::runtime_work::spawn(move || {
                                            let _ = crate::adb::send_tap(&ser, x1, y1);
                                        });
                                    }
                                }
                            }
                        } else if screen_resp.clicked() {
                            if let Some(pos) = screen_resp.interact_pointer_pos() {
                                let (dev_w, dev_h) = (self.adb_mirror_device_res.0 as f32, self.adb_mirror_device_res.1 as f32);
                                let x = (((pos.x - screen_rect.min.x) / screen_rect.width()) * dev_w).clamp(0.0, dev_w) as i32;
                                let y = (((pos.y - screen_rect.min.y) / screen_rect.height()) * dev_h).clamp(0.0, dev_h) as i32;
                                let ser = serial.to_string();
                                launcher_core::runtime_work::spawn(move || {
                                    let _ = crate::adb::send_tap(&ser, x, y);
                                });
                            }
                        }
                    } else {
                        // Connecting placeholder
                        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(screen_rect), |ui| {
                            ui.vertical_centered(|ui| {
                                ui.add_space(screen_h * 0.4);
                                ui.label(RichText::new(crate::lucide::SCREEN_SHARE).size(36.0).color(Color32::from_rgb(56, 189, 248)));
                                ui.add_space(10.0);
                                ui.label(RichText::new("Connecting to Android Display...").size(12.5).strong().color(Color32::WHITE));
                                ui.label(RichText::new("Built-in native frame grabber").size(10.0).color(p.text_muted));
                                ui.add_space(12.0);
                                let btn_start = egui::Button::new(RichText::new("Start Streaming").size(11.0).color(Color32::WHITE))
                                    .fill(p.accent)
                                    .rounding(Rounding::same(6.0));
                                if ui.add(btn_start).clicked() {
                                    self.start_builtin_mirror(serial);
                                }
                            });
                        });
                    }

                    ui.add_space(8.0);

                    // Android Hardware Navigation Pill Bar
                    Frame::none()
                        .fill(Color32::from_rgb(18, 20, 28))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(32, 36, 50)))
                        .rounding(Rounding::same(999.0))
                        .inner_margin(egui::Margin::symmetric(14.0, 5.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let nav_btns = [
                                    ("◀ Back", 4u32),
                                    ("● Home", 3u32),
                                    ("■ Recents", 187u32),
                                    ("🔈 Vol-", 25u32),
                                    ("🔊 Vol+", 24u32),
                                    ("⏻ Power", 26u32),
                                ];
                                for (label, keycode) in nav_btns {
                                    let btn = egui::Button::new(RichText::new(label).size(10.5).color(p.text_secondary))
                                        .fill(Color32::TRANSPARENT)
                                        .rounding(Rounding::same(999.0));
                                    if ui.add(btn).clicked() {
                                        let ser = serial.to_string();
                                        launcher_core::runtime_work::spawn(move || {
                                            let _ = crate::adb::send_keyevent(&ser, keycode);
                                        });
                                    }
                                    ui.add_space(4.0);
                                }
                            });
                        });
                });
            });
        });
    }
}
