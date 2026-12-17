#[allow(dead_code)]
impl LauncherApp {
    // ═════════════════════════════════════════════════════════════════════════
    // TAB 5: PHONE LINK PHOTOS GALLERY & LIGHTBOX
    // ═════════════════════════════════════════════════════════════════════════
    fn render_adb_photos_tab(&mut self, ui: &mut Ui, adb_dev: &crate::config::AdbDeviceConfig) {
        let p = self.palette();
        let serial = adb_dev.serial.clone();

        if self.adb_queries_loaded.insert("photos".to_string()) {
            self.adb_photos = crate::adb::list_photos(Some(&serial));
        }

        let mut action_download: Option<String> = None;
        let mut action_delete: Option<String> = None;

        ScrollArea::vertical()
            .id_salt("adb_photos_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Header Bar
                Frame::none()
                    .fill(p.bg_card)
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(16.0, 12.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::lucide::IMAGE).size(16.0).color(Color32::from_rgb(244, 114, 182)));
                            ui.label(RichText::new("Photos & Camera Roll").size(15.0).strong().color(p.text_primary));
                            ui.label(RichText::new(format!("({} photos)", self.adb_photos.len())).size(11.0).color(p.text_muted));

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let btn_refresh = egui::Button::new(RichText::new(format!("{} Refresh Gallery", crate::lucide::REFRESH_CW)).size(11.0).color(p.text_secondary))
                                    .fill(p.bg_button)
                                    .rounding(Rounding::same(6.0));
                                if ui.add(btn_refresh).clicked() {
                                    self.adb_photos = crate::adb::list_photos(Some(&serial));
                                }
                            });
                        });
                    });

                ui.add_space(12.0);

                if self.adb_photos.is_empty() {
                    let clicked = render_empty_state_card(
                        ui,
                        &p,
                        crate::lucide::IMAGE,
                        Color32::from_rgb(244, 114, 182),
                        "No Photos Found",
                        "No camera photos or images found on device storage.",
                        Some("Refresh Gallery"),
                    );
                    if clicked {
                        self.adb_photos = crate::adb::list_photos(Some(&serial));
                    }
                } else {
                    let num_cols = 4;
                    let card_w = ((ui.available_width() - ((num_cols - 1) as f32 * 12.0)) / num_cols as f32).max(100.0);

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(12.0, 12.0);
                        for photo in &self.adb_photos {
                            let photo_clone = photo.clone();
                            Frame::none()
                                .fill(Color32::from_rgb(18, 20, 29))
                                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(34, 38, 54)))
                                .rounding(Rounding::same(12.0))
                                .inner_margin(egui::Margin::symmetric(10.0, 10.0))
                                .show(ui, |ui| {
                                    ui.set_width(card_w);
                                    ui.vertical(|ui| {
                                        // Visual Photo Canvas Placeholder
                                        let canvas_resp = Frame::none()
                                            .fill(Color32::from_rgb(24, 28, 42))
                                            .rounding(Rounding::same(8.0))
                                            .inner_margin(egui::Margin::symmetric(12.0, 28.0))
                                            .show(ui, |ui| {
                                                ui.vertical_centered(|ui| {
                                                    ui.label(RichText::new(crate::lucide::IMAGE).size(32.0).color(Color32::from_rgb(244, 114, 182)));
                                                    ui.add_space(4.0);
                                                    ui.label(RichText::new("HIGH RES JPEG").size(9.0).monospace().color(p.text_muted));
                                                });
                                            });

                                        if canvas_resp.response.interact(egui::Sense::click()).clicked() {
                                            self.adb_selected_photo = Some(photo_clone.clone());
                                        }

                                        ui.add_space(8.0);
                                        ui.add(egui::Label::new(RichText::new(&photo.name).size(11.0).strong().color(p.text_primary)).truncate());

                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(&photo.size_str).size(9.5).monospace().color(Color32::from_rgb(56, 189, 248)));
                                            ui.label(RichText::new("•").size(9.5).color(p.text_muted));
                                            ui.add(egui::Label::new(RichText::new(&photo.date_str).size(9.0).color(p.text_muted)).truncate());
                                        });

                                        ui.add_space(6.0);

                                        // Action buttons row
                                        ui.horizontal(|ui| {
                                            let btn_view = egui::Button::new(RichText::new("👁 View").size(10.0).color(p.text_primary))
                                                .fill(p.bg_button)
                                                .rounding(Rounding::same(6.0));
                                            if ui.add(btn_view).clicked() {
                                                self.adb_selected_photo = Some(photo_clone.clone());
                                            }

                                            let btn_dl = egui::Button::new(RichText::new("💾 Save").size(10.0).color(Color32::from_rgb(74, 222, 128)))
                                                .fill(Color32::from_rgb(20, 45, 30))
                                                .rounding(Rounding::same(6.0));
                                            if ui.add(btn_dl).hover_tip("Download to host ~/Downloads").clicked() {
                                                action_download = Some(photo_clone.path.clone());
                                            }

                                            let btn_del = egui::Button::new(RichText::new("🗑").size(10.0).color(Color32::from_rgb(248, 113, 113)))
                                                .fill(Color32::from_rgb(45, 20, 20))
                                                .rounding(Rounding::same(6.0));
                                            if ui.add(btn_del).hover_tip("Delete from phone").clicked() {
                                                action_delete = Some(photo_clone.path.clone());
                                            }
                                        });
                                    });
                                });
                        }
                    });
                }
            });

        if let Some(path) = action_download {
            match crate::adb::pull_photo_to_downloads(Some(&serial), &path) {
                Ok(msg) => self.adb_status_msg = Some((msg, false, Instant::now())),
                Err(e) => self.adb_status_msg = Some((format!("Download failed: {}", e), true, Instant::now())),
            }
        }

        if let Some(path) = action_delete {
            match crate::adb::delete_device_photo(Some(&serial), &path) {
                Ok(_) => {
                    self.adb_photos.retain(|p| p.path != path);
                    self.adb_status_msg = Some(("Photo deleted from device".to_string(), false, Instant::now()));
                }
                Err(e) => self.adb_status_msg = Some((format!("Photo delete failed: {e}"), true, Instant::now())),
            }
        }
    }
}
