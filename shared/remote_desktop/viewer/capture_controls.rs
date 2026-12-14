impl Viewer {
    fn take_screenshot(&mut self, ctx: &egui::Context) {
        let frame = if let Some(connection) = &self.connection {
            let connection = connection.lock().unwrap();
            if connection.receiving_frame {
                self.screenshot_queued = true;
                return;
            }
            connection.framebuffer.snapshot()
        } else {
            self.framebuffer.snapshot()
        };
        self.screenshot_queued = false;
        let Some(frame) = frame else { return };
        let (sender, receiver) = mpsc::channel();
        self.screenshot = Some(receiver);
        self.screenshot_result = None;
        let host = self.host_name.clone();
        let protocol = self.protocol.label();
        let ctx = ctx.clone();
        let copy = self.copy_screenshot;
        let folder = self.screenshot_folder.clone();
        std::thread::spawn(move || {
            let _ = sender.send(super::screenshot::save_with_clipboard(
                frame, &host, protocol, copy, folder,
            ));
            ctx.request_repaint();
        });
    }

    fn toggle_recording(&mut self, ctx: &egui::Context) {
        if let Some(recording) = &self.recording {
            recording.stop();
            return;
        }
        if let Some(connection) = &self.connection {
            if connection.lock().unwrap().connected && self.texture.is_some() {
                self.recording_result = None;
                self.recording = Some(super::recording::Recording::start(
                    connection.clone(),
                    ctx.clone(),
                    self.recording_folder.clone(),
                    self.ffmpeg_path.clone(),
                    self.recording_fps,
                    self.recording_format,
                ));
            }
        }
    }

    fn show_capture_controls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, connected: bool) {
        let screenshot_tooltip = if self.screenshot_queued {
            "Waiting for a remote frame"
        } else if self.screenshot.is_some() {
            "Saving screenshot"
        } else {
            "Save screenshot"
        };
        if toolbar_icon_button(
            ui,
            crate::lucide::IMAGE,
            screenshot_tooltip,
            self.texture.is_some() && self.screenshot.is_none() && !self.screenshot_queued,
        )
        .clicked()
        {
            self.take_screenshot(ctx);
        }
        if let Some(recorder) = &self.recording {
            let paused = recorder.paused();
            let color = if paused {
                egui::Color32::from_rgb(245, 189, 82)
            } else {
                egui::Color32::from_rgb(255, 64, 73)
            };
            let seconds = recorder.duration().as_secs();
            egui::Frame::none()
                .fill(egui::Color32::from_rgb(14, 20, 30))
                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(44, 57, 74)))
                .rounding(egui::Rounding::same(18.0))
                .inner_margin(egui::Margin::symmetric(7.0, 3.0))
                .show(ui, |ui| {
                    ui.spacing_mut().interact_size.y = 23.0;
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let (dot, _) = ui.allocate_exact_size(egui::vec2(13.0, 23.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 6.0, color.gamma_multiply(0.25));
                    ui.painter().circle_filled(dot.center(), 3.8, color);
                    ui.separator();
                    ui.label(egui::RichText::new(format!("{:02}:{:02}", seconds / 60, seconds % 60))
                        .size(13.0).monospace().strong().color(egui::Color32::WHITE))
                        .hover_tip(format!("{} · {}", if paused { "Paused" } else { "Recording" },
                            crate::sensors::format_bytes(recorder.output_bytes())));
                    let (icon, tip) = if paused {
                        (crate::lucide::PLAY, "Resume recording")
                    } else {
                        (crate::lucide::PAUSE, "Pause recording")
                    };
                    let pause = egui::Button::new(toolbar_icon_text(icon))
                        .fill(egui::Color32::from_rgb(31, 42, 58))
                        .rounding(egui::Rounding::same(7.0)).min_size(egui::vec2(24.0, 23.0));
                    if toolbar_tip(ui.add(pause), tip).clicked() {
                        recorder.toggle_pause();
                        ctx.request_repaint();
                    }
                    let stop = egui::Button::new(toolbar_icon_text(crate::lucide::STOP)
                        .color(egui::Color32::from_rgb(255, 90, 99)))
                        .fill(egui::Color32::from_rgb(72, 26, 34))
                        .rounding(egui::Rounding::same(7.0)).min_size(egui::vec2(24.0, 23.0));
                    if toolbar_tip(ui.add(stop), "Stop and save recording").clicked() {
                        recorder.stop();
                    }
                });
            if !paused {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        } else if toolbar_icon_button(
            ui,
            crate::lucide::CIRCLE_DOT,
            "Start recording",
            connected && self.texture.is_some(),
        ).clicked() {
            self.toggle_recording(ctx);
        }
        if toolbar_toggle_button(
            ui,
            crate::lucide::COPY,
            "Copy viewer screenshots to this PC’s clipboard",
            self.copy_screenshot,
            true,
        )
        .clicked()
        {
            self.copy_screenshot = !self.copy_screenshot;
        }
    }
}
