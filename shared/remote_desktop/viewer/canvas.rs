impl Viewer {
    fn show_canvas(
        &mut self,
        ctx: &egui::Context,
        frame: &ViewerFrame,
        resizing: bool,
        transfer_overlay: Option<egui::Rect>,
    ) {
        egui::CentralPanel::default().show(ctx, |ui| {
            if self.dynamic_resize {
                let size = ctx.screen_rect().size() * ctx.pixels_per_point();
                let dimensions = super::rdp::display_dimensions(size.x as u32, size.y as u32);
                if (frame.connected || self.connection.is_none())
                    && self.last_window_size != Some(dimensions)
                {
                    self.last_window_size = Some(dimensions);
                    if frame.connected {
                        self.resize_deadline = Some(Instant::now() + Duration::from_millis(300));
                    } else if self.connection.is_none() {
                        ctx.request_repaint();
                    }
                }
            }
            if let Some(deadline) = self.resize_deadline {
                if Instant::now() >= deadline {
                    self.resize_deadline = None;
                    self.reconnect(ctx);
                    return;
                }
                ctx.request_repaint_after(deadline.saturating_duration_since(Instant::now()));
            }
            if resizing {
                ui.painter().rect_filled(ui.max_rect(), 0.0, egui::Color32::BLACK);
                return;
            }
            let Some(texture) = &self.texture else {
                self.send_loading_keyboard(ctx);
                if frame.password_retry && self.session_host.is_some() {
                    self.show_password_retry(ui, ctx, &frame.status);
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.label(if frame.finished {
                            "Connection ended"
                        } else {
                            &frame.status
                        });
                    });
                }
                return;
            };
            let native = texture.size_vec2() / ctx.pixels_per_point();
            let pixels = texture.size();
            let mut clip = ui.clip_rect();
            let screen = if self.scaling == Scaling::Native {
                egui::ScrollArea::both()
                    .show(ui, |ui| {
                        clip = ui.clip_rect();
                        ui.image((texture.id(), native)).rect
                    })
                    .inner
            } else {
                let canvas = ui.available_rect_before_wrap();
                let size = if self.scaling == Scaling::Fit {
                    native * (canvas.width() / native.x).min(canvas.height() / native.y)
                } else {
                    canvas.size()
                };
                let screen = egui::Rect::from_center_size(canvas.center(), size);
                ui.painter().image(
                    texture.id(),
                    screen,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
                screen
            };
            if self.protocol == DesktopProtocol::Vnc && self.show_vnc_cursor {
                if let (Some(texture), Some((_, hotspot, Some(position), _))) =
                    (&self.vnc_cursor_texture, &frame.remote_cursor)
                {
                    let scale = egui::vec2(
                        screen.width() / pixels[0] as f32,
                        screen.height() / pixels[1] as f32,
                    );
                    let cursor_origin = screen.min
                        + egui::vec2(
                            (position[0] as f32 - hotspot[0] as f32) * scale.x,
                            (position[1] as f32 - hotspot[1] as f32) * scale.y,
                        );
                    ui.painter().with_clip_rect(clip).image(
                        texture.id(),
                        egui::Rect::from_min_size(cursor_origin, texture.size_vec2() * scale),
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
            }
            self.send_input(ctx, screen, clip, pixels, transfer_overlay);
        });
        self.after_canvas(ctx);
    }
}

fn write_test_pattern(framebuffer: &mut Framebuffer) -> Result<(), &'static str> {
    let size = [960, 540];
    framebuffer.resize(size)?;
    let mut rgba = Vec::with_capacity(size[0] * size[1] * 4);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let checker = if (x / 60 + y / 60) % 2 == 0 { 120 } else { 75 };
            rgba.extend_from_slice(&[
                (x * 255 / size[0]) as u8,
                (y * 255 / size[1]) as u8,
                checker,
                255,
            ]);
        }
    }
    framebuffer.write_rgba(
        Region {
            origin: [0, 0],
            size,
        },
        &rgba,
    )
}
