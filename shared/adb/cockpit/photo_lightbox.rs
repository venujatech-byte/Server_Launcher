#[allow(dead_code)]
impl LauncherApp {
    fn render_adb_photo_lightbox(&mut self, ctx: &egui::Context, serial: &str) {
        let photo = match &self.adb_selected_photo {
            Some(p) => p.clone(),
            None => return,
        };

        if self.adb_photo_preview.as_ref().map(|(path, _)| path.as_str()) != Some(photo.path.as_str()) {
            match crate::adb::read_remote_file(serial, &photo.path)
                .and_then(|bytes| image::load_from_memory(&bytes).map_err(|e| format!("Invalid image: {e}")))
            {
                Ok(image) => {
                    let rgba = image.to_rgba8();
                    let size = [rgba.width() as usize, rgba.height() as usize];
                    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
                    self.adb_photo_preview = Some((photo.path.clone(), Ok(ctx.load_texture(
                        format!("adb_photo_{}", photo.name), color_image, egui::TextureOptions::LINEAR,
                    ))));
                }
                Err(e) => {
                    self.adb_photo_preview = Some((photo.path.clone(), Err(e.clone())));
                    self.adb_status_msg = Some((format!("Photo preview failed: {e}"), true, Instant::now()));
                }
            }
        }

        let screen = ctx.screen_rect();
        let p = self.palette();

        let backdrop_area = egui::Area::new(egui::Id::new("adb_lightbox_backdrop"))
            .fixed_pos(screen.min)
            .order(egui::Order::Middle);
        let bg_resp = backdrop_area
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter().rect_filled(rect, 0.0, Color32::from_black_alpha(190));
                resp
            })
            .inner;

        if bg_resp.clicked() || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.adb_selected_photo = None;
            return;
        }

        let modal_w = 640.0_f32.min(screen.width() - 32.0);
        let mut close_modal = false;
        let mut do_download: Option<String> = None;

        egui::Window::new("Photo Preview Lightbox")
            .id(egui::Id::new("adb_photo_lightbox_dialog"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .current_pos(screen.center())
            .pivot(Align2::CENTER_CENTER)
            .min_width(modal_w)
            .max_width(modal_w)
            .frame(
                Frame::none()
                    .fill(Color32::from_rgb(16, 17, 24))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(34, 38, 54)))
                    .rounding(Rounding::same(16.0))
                    .shadow(egui::epaint::Shadow {
                        offset: egui::vec2(0.0, 14.0),
                        blur: 32.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(180),
                    })
                    .inner_margin(egui::Margin::symmetric(20.0, 16.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(crate::lucide::IMAGE).size(16.0).color(Color32::from_rgb(244, 114, 182)));
                    ui.label(RichText::new(&photo.name).size(14.0).strong().color(p.text_primary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let btn_x = egui::Button::new(RichText::new(crate::lucide::X).size(13.0).color(p.text_secondary))
                            .fill(p.bg_button)
                            .rounding(Rounding::same(6.0));
                        if ui.add(btn_x).clicked() {
                            close_modal = true;
                        }
                    });
                });

                ui.add_space(12.0);

                Frame::none()
                    .fill(Color32::from_rgb(10, 12, 18))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(28, 32, 46)))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(24.0, 48.0))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            if let Some((_, Ok(texture))) = &self.adb_photo_preview {
                                let source = texture.size_vec2();
                                let max_size = Vec2::new(ui.available_width().min(560.0), 440.0);
                                let fit = (max_size.x / source.x).min(max_size.y / source.y).min(1.0);
                                ui.image((texture.id(), source * fit));
                            } else if self.adb_photo_preview.as_ref().is_some_and(|(_, result)| result.is_err()) {
                                ui.label(RichText::new("Could not load photo preview").size(11.0).color(p.danger));
                            } else {
                                ui.label(RichText::new(crate::lucide::IMAGE).size(48.0).color(Color32::from_rgb(244, 114, 182)));
                                ui.label(RichText::new("Loading photo preview…").size(11.0).color(p.text_muted));
                            }
                            ui.add_space(8.0);
                            ui.label(RichText::new(format!("{} • {} • {}", photo.name, photo.size_str, photo.date_str)).size(10.5).color(Color32::from_rgb(56, 189, 248)));
                        });
                    });

                ui.add_space(14.0);

                ui.horizontal(|ui| {
                    let btn_dl = egui::Button::new(RichText::new(format!("{} Download to Host PC", crate::lucide::DOWNLOAD)).size(11.5).strong().color(Color32::WHITE))
                        .fill(Color32::from_rgb(22, 163, 74))
                        .rounding(Rounding::same(8.0))
                        .min_size(Vec2::new(160.0, 32.0));
                    if ui.add(btn_dl).clicked() {
                        do_download = Some(photo.path.clone());
                    }

                    ui.add_space(8.0);

                    let btn_copy = egui::Button::new(RichText::new("📋 Copy Path").size(11.0).color(p.text_secondary))
                        .fill(p.bg_button)
                        .rounding(Rounding::same(8.0));
                    if ui.add(btn_copy).clicked() {
                        ui.output_mut(|o| o.copied_text = photo.path.clone());
                        self.adb_status_msg = Some(("Path copied to clipboard".to_string(), false, Instant::now()));
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let btn_close = egui::Button::new(RichText::new("Close").size(11.0).color(p.text_secondary))
                            .fill(p.bg_button)
                            .rounding(Rounding::same(8.0));
                        if ui.add(btn_close).clicked() {
                            close_modal = true;
                        }
                    });
                });
            });

        if close_modal {
            self.adb_selected_photo = None;
        }

        if let Some(path) = do_download {
            match crate::adb::pull_photo_to_downloads(Some(serial), &path) {
                Ok(msg) => self.adb_status_msg = Some((msg, false, Instant::now())),
                Err(e) => self.adb_status_msg = Some((format!("Download failed: {}", e), true, Instant::now())),
            }
        }
    }
}
