impl Viewer {
    fn show_connection_overlay(&mut self, ctx: &egui::Context, frame: &ViewerFrame, resizing: bool) {
        if resizing || (!frame.connected && !frame.finished && !frame.password_retry && self.connection.is_some()) {
            if self.connection_backdrop.is_none() && self.texture.is_some() {
                if let Some(frame) = self.connection.as_ref()
                    .and_then(|connection| connection.lock().unwrap().framebuffer.snapshot())
                {
                    self.connection_backdrop = Some(ctx.load_texture(
                        "remote-connection-backdrop", blurred_backdrop(&frame), egui::TextureOptions::LINEAR,
                    ));
                }
            }
            let mut cancel = false;
            egui::Area::new(egui::Id::new("remote_connection_overlay"))
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .movable(false)
                .show(ctx, |ui| {
                    let screen = ctx.screen_rect();
                    let background = ui.painter().with_clip_rect(screen);
                    if let Some(texture) = &self.connection_backdrop {
                        background.image(
                            texture.id(), screen,
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                    }
                    background.rect_filled(screen, 0.0, crate::modals::MODAL_BACKDROP_TINT);
                    egui::Frame::popup(ui.style())
                        .stroke(egui::Stroke::NONE)
                        .inner_margin(egui::Margin::same(20.0))
                        .rounding(16.0)
                        .show(ui, |ui| {
                        ui.set_width((ctx.screen_rect().width() - 64.0).clamp(200.0, 320.0));
                        ui.vertical_centered(|ui| {
                            ui.add_space(14.0);
                            ui.add(egui::Spinner::new().size(40.0).color(TOOLBAR_BLUE));
                            ui.add_space(12.0);
                            if resizing {
                                ui.heading("Reconnecting");
                                ui.label("Applying the new display resolution.");
                                ctx.request_repaint_after(Duration::from_millis(100));
                            } else if let Some(deadline) = frame.reconnect_at {
                                let remaining = deadline.saturating_duration_since(Instant::now());
                                ui.heading(format!("Reconnecting in {}s", remaining.as_secs_f64().ceil() as u64));
                                ui.label("Connection lost. Trying again automatically.");
                                ctx.request_repaint_after(Duration::from_millis(100));
                            } else {
                                ui.heading(if self.connection_backdrop.is_some() { "Reconnecting" } else { "Connecting" });
                                ui.label(&frame.status);
                            }
                            ui.add_space(12.0);
                            cancel = ui.button(if frame.reconnect_at.is_some() { "Cancel retry" } else { "Cancel" }).clicked();
                            ui.add_space(10.0);
                        });
                    });
                });
            if cancel {
                let mut close = true;
                if let Some(connection) = &self.connection {
                    let mut connection = connection.lock().unwrap();
                    if connection.reconnect_at.take().is_some() {
                        connection.finished = true;
                        close = false;
                        ctx.request_repaint();
                    }
                }
                if close {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        } else {
            self.connection_backdrop = None;
        }
    }
}

fn blurred_backdrop(frame: &egui::ColorImage) -> egui::ColorImage {
    let [source_w, source_h] = frame.size;
    let width = source_w.min(160);
    let height = (source_h * width / source_w).clamp(1, 160);
    let thumbnail = image::RgbaImage::from_fn(width as u32, height as u32, |x, y| {
        let index = y as usize * source_h / height * source_w + x as usize * source_w / width;
        image::Rgba(frame.pixels[index].to_array())
    });
    let blurred = image::imageops::blur(&thumbnail, 3.5);
    egui::ColorImage::from_rgba_unmultiplied([width, height], blurred.as_raw())
}
