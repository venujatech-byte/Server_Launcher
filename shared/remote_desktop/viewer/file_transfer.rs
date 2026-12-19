const TRANSFER_BLUE: egui::Color32 = egui::Color32::from_rgb(53, 132, 228);
const TRANSFER_MUTED: egui::Color32 = egui::Color32::from_rgb(154, 160, 176);
const TRANSFER_ACCENT_BG: egui::Color32 = egui::Color32::from_rgb(29, 47, 72);
const TRANSFER_ROW_BG: egui::Color32 = egui::Color32::from_rgb(37, 40, 51);

fn transfer_icon(ui: &mut egui::Ui, icon: &str, accent: bool, size: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::hover());
    paint_transfer_icon(ui, rect, icon, accent);
    response
}

fn paint_transfer_icon(ui: &egui::Ui, rect: egui::Rect, icon: &str, accent: bool) {
    let (fill, color) = if accent {
        (TRANSFER_ACCENT_BG, TRANSFER_BLUE)
    } else {
        (TRANSFER_ROW_BG, ui.visuals().text_color())
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon,
        egui::FontId::proportional(rect.height() * 0.58), color);
}

fn transfer_offer_row(ui: &mut egui::Ui, icon: &str, label: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label));
    let fill = if response.hovered() { ui.visuals().widgets.hovered.weak_bg_fill } else { TRANSFER_ROW_BG };
    ui.painter().rect_filled(rect, 10.0, fill);
    paint_transfer_icon(ui, egui::Rect::from_center_size(egui::pos2(rect.left() + 22.0, rect.center().y), egui::Vec2::splat(28.0)), icon, true);
    let text_rect = egui::Rect::from_min_max(rect.min + egui::vec2(44.0, 0.0), rect.max - egui::vec2(25.0, 0.0));
    ui.painter().with_clip_rect(text_rect).text(text_rect.left_center(), egui::Align2::LEFT_CENTER, label,
        egui::FontId::proportional(13.0), ui.visuals().text_color());
    ui.painter().text(egui::pos2(rect.right() - 14.0, rect.center().y),
        egui::Align2::CENTER_CENTER, crate::lucide::CHEVRON_RIGHT, egui::FontId::proportional(14.0), TRANSFER_MUTED);
    if response.has_focus() {
        ui.painter().rect_stroke(rect, 10.0, egui::Stroke::new(2.0_f32, TRANSFER_BLUE));
    }
    response
}

impl Viewer {
    fn show_file_transfer(
        &mut self,
        ctx: &egui::Context,
        frame: &ViewerFrame,
        toolbar: &ToolbarActions,
    ) -> Option<egui::Rect> {
        let screen = toolbar.screen;
        let connected = frame.connected;
        let (remote_clipboard_revision, remote_clipboard_file_count) = frame.remote_clipboard_offer;
        let clipboard_file_download_progress = &frame.clipboard_file_download_progress;
        let mut dropped = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect::<Vec<_>>()
        });
        if let Some(result) = self.transfer.as_mut().and_then(crate::app::DesktopTransfer::poll) {
            self.transfer = None;
            self.transfer_result = Some(result);
        }
        let show_remote_offer = connected
            && !self.view_only
            && self.receive_clipboard
            && remote_clipboard_file_count > 0;
        let show_local_offer = connected
            && !self.view_only
            && self.send_clipboard
            && ctx.input(|input| input.focused)
            && !self.clipboard_upload_offer.is_empty();
        let transfer_active = self.transfer.is_some() || clipboard_file_download_progress.is_some();
        let mut start_download = toolbar.begin_clipboard_download;
        let mut start_upload = toolbar.begin_clipboard_upload;
        let mut dismiss_prompt = false;
        let show_clipboard_prompt = !self.clipboard_prompt_dismissed
            && ((show_remote_offer && self.connection.as_ref().is_some_and(|connection| {
                connection.lock().unwrap().remote_offer_has_non_image
            })) || (show_local_offer && self.clipboard_upload_offer.iter()
                .any(|path| !super::clipboard_image::is_image_file(path))));
        let mut transfer_overlay = None;
        if !self.transfer_hidden && (transfer_active || self.transfer_result.is_some() || show_clipboard_prompt) {
            let preferred_width = if transfer_active { 400.0 } else { 300.0 };
            let width = (screen.width() - 48.0).clamp(180.0, preferred_width);
            let window = egui::Area::new(egui::Id::new("clipboard_file_transfer"))
                .default_pos(egui::pos2(screen.right() - width - 40.0, screen.top() + 56.0))
                .order(egui::Order::Foreground)
                .movable(true)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style())
                        .fill(egui::Color32::from_rgb(22, 25, 34))
                        .stroke(egui::Stroke::NONE)
                        .rounding(16.0)
                        .inner_margin(egui::Margin::same(16.0))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                ui.spacing_mut().item_spacing.y = 10.0;
                                let upload = self.transfer_upload;
                                let direction_icon = if upload { crate::lucide::UPLOAD } else { crate::lucide::DOWNLOAD };
                                let is_offer = !transfer_active && self.transfer_result.is_none();
                                let title = |ui: &mut egui::Ui| {
                                    let icon = if is_offer { crate::lucide::CLIPBOARD } else { direction_icon };
                                    transfer_icon(ui, icon, true, 25.0).on_hover_text("Drag to move");
                                    let title = if is_offer { "Clipboard file transfer" } else { "File transfer" };
                                    ui.label(egui::RichText::new(title).size(14.0).strong());
                                };
                                let mut actions = |ui: &mut egui::Ui| {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let cancel_label = if upload { "Cancel upload" } else { "Cancel download" };
                                        let cancel = egui::Button::new(egui::RichText::new(cancel_label)
                                            .color(egui::Color32::from_rgb(245, 138, 149)))
                                            .fill(egui::Color32::from_rgb(42, 29, 39))
                                            .rounding(8.0)
                                            .min_size(egui::vec2(0.0, 26.0));
                                        if ui.add(cancel).clicked() {
                                            if let Some(transfer) = &self.transfer {
                                                transfer.cancel();
                                            } else if let Some(connection) = &self.connection {
                                                connection.lock().unwrap().send_input(Input::CancelClipboardDownload);
                                            }
                                        }
                                        let hide = egui::Button::new(format!("{} Hide", crate::lucide::EYE_OFF))
                                            .fill(TRANSFER_ROW_BG)
                                            .rounding(8.0)
                                            .min_size(egui::vec2(0.0, 26.0));
                                        if ui.add(hide).on_hover_text("Show progress again from the toolbar").clicked() {
                                            self.transfer_hidden = true;
                                        }
                                    });
                                };
                                ui.horizontal(|ui| {
                                    title(ui);
                                    if transfer_active && width >= 300.0 {
                                        actions(ui);
                                    }
                                });
                                if transfer_active && width < 300.0 {
                                    actions(ui);
                                }
                                if transfer_active {
                                    let details = if let Some(transfer) = &self.transfer {
                                        transfer.progress.as_ref().map(|progress| (
                                            progress.name.as_str(), progress.completed, progress.count,
                                            progress.bytes, progress.total_bytes, progress.speed,
                                            progress.next.as_deref(),
                                        ))
                                    } else {
                                        clipboard_file_download_progress.as_ref().map(|progress| (
                                            progress.name.as_str(), progress.completed, progress.total,
                                            progress.bytes, progress.size, None, None,
                                        ))
                                    };
                                    let status = if upload { "Uploading" } else { "Downloading" };
                                    let (name, completed, count, bytes, total, speed, next) =
                                        details.unwrap_or((if upload { "Preparing upload…" } else { "Preparing download…" }, 0, 0, 0, None, None, None));
                                    let fraction = total.filter(|total| *total > 0)
                                        .map(|total| (bytes as f32 / total as f32).clamp(0.0, 1.0));
                                    ui.horizontal(|ui| {
                                        transfer_icon(ui, crate::lucide::FILE_TEXT, false, 36.0);
                                        let name_width = (ui.available_width() - 56.0).max(0.0);
                                        ui.vertical(|ui| {
                                            ui.set_width(name_width);
                                            let name = name.escape_debug().to_string();
                                            ui.add(egui::Label::new(egui::RichText::new(&name).size(15.0).strong()).truncate())
                                                .on_hover_text(name);
                                            if count > 0 {
                                                ui.label(egui::RichText::new(format!("Item {} of {count}", completed + 1)).color(TRANSFER_MUTED));
                                            }
                                        });
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if let Some(fraction) = fraction {
                                                ui.label(egui::RichText::new(format!("{:.0}%", fraction * 100.0)).size(23.0).strong());
                                            } else {
                                                ui.spinner();
                                            }
                                        });
                                    });
                                    ui.add(egui::ProgressBar::new(fraction.unwrap_or(0.0))
                                        .desired_width(width)
                                        .desired_height(6.0)
                                        .fill(TRANSFER_BLUE));
                                    ui.horizontal(|ui| {
                                        if details.is_some() {
                                            let bytes = crate::sensors::format_bytes(bytes);
                                            let amount = total.map_or(bytes.clone(), |total| format!("{bytes} / {}", crate::sensors::format_bytes(total)));
                                            ui.label(amount);
                                        }
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.label(egui::RichText::new(status).color(TRANSFER_MUTED));
                                            ui.label(egui::RichText::new("•").color(TRANSFER_BLUE));
                                        });
                                    });
                                    if let Some(speed) = speed {
                                        ui.weak(format!("{} /s", crate::sensors::format_bytes(speed)));
                                    }
                                    if let Some(next) = next {
                                        ui.add(egui::Label::new(format!("Next: {}", next.escape_debug())).truncate())
                                            .on_hover_text(next);
                                    }
                                } else if let Some(result) = self.transfer_result.clone() {
                                    let (message, failed) = match result {
                                        Ok(message) => (message, false),
                                        Err(message) => (message, true),
                                    };
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(if failed {
                                            egui::RichText::new(&message).color(ui.visuals().error_fg_color)
                                        } else {
                                            egui::RichText::new(&message)
                                        });
                                        if ui.button("Dismiss").clicked() {
                                            self.transfer_result = None;
                                            self.clipboard_prompt_dismissed = true;
                                        }
                                    });
                                } else {
                                    if show_remote_offer && !self.clipboard_prompt_dismissed {
                                        let label = if remote_clipboard_file_count == 1 {
                                            "Download 1 copied file".to_owned()
                                        } else {
                                            format!("Download {remote_clipboard_file_count} copied files")
                                        };
                                        start_download |= transfer_offer_row(ui, crate::lucide::DOWNLOAD, &label).clicked();
                                    }
                                    if show_local_offer && !self.clipboard_prompt_dismissed {
                                        let count = self.clipboard_upload_offer.len();
                                        let label = if count == 1 {
                                            "Upload 1 copied file".to_owned()
                                        } else {
                                            format!("Upload {count} copied files")
                                        };
                                        start_upload |= ui.add_enabled_ui(dropped.is_empty(), |ui| {
                                            transfer_offer_row(ui, crate::lucide::UPLOAD, &label)
                                        }).inner.clicked();
                                    }
                                    if show_clipboard_prompt {
                                        dismiss_prompt = ui.add(egui::Button::new(egui::RichText::new("Cancel").color(TRANSFER_MUTED))
                                            .fill(egui::Color32::from_rgb(18, 21, 29))
                                            .rounding(9.0)
                                            .min_size(egui::vec2(width, 30.0))).clicked();
                                    }
                                }
                            });
                        });
                });
            transfer_overlay = Some(window.response.rect);
        }
        if start_download {
            if let Some(directory) = crate::file_picker::FileDialog::new()
                .set_title("Choose a folder for remote clipboard files")
                .pick_folder()
            {
                if let Some(connection) = &self.connection {
                    let connection = connection.lock().unwrap();
                    if connection.connected && connection.connected_since == frame.connected_since {
                        self.transfer_upload = false;
                        self.transfer_hidden = false;
                        if self.protocol == DesktopProtocol::Rdp {
                            connection.send_input(Input::DownloadClipboardFiles {
                                directory,
                                revision: remote_clipboard_revision,
                            });
                            self.transfer_result = None;
                        } else if connection.remote_clipboard_offer.0 == remote_clipboard_revision {
                            if let Some(host) = &self.session_host {
                                self.transfer = Some(crate::app::DesktopTransfer::clipboard_download(
                                    host,
                                    connection.remote_clipboard_paths.clone(),
                                    directory,
                                    ctx.clone(),
                                ));
                                self.transfer_result = None;
                            }
                        }
                    }
                }
            }
        }
        if start_upload && self.connection_source.legacy_path().is_none() {
            self.transfer_result = Some(Err("SSH clipboard file upload is unavailable in protected direct RDP.".into()));
        } else if start_upload {
            let paths = self.clipboard_upload_offer.clone();
            if paths.is_empty() {
                self.transfer_result = Some(Err(
                    "No local files were detected on the clipboard. Copy files in your local file manager and try Upload again.".into(),
                ));
            } else {
                self.pending_upload_paths = Some(paths);
                self.remote_upload_picker = Some(crate::app::DesktopDirectoryPicker::default());
                self.transfer_result = None;
                self.clipboard_prompt_dismissed = true;
            }
        }
        let picker_result = self.remote_upload_picker.as_mut().and_then(|picker| {
            self.session_host.as_ref().and_then(|host| {
                picker.show(
                    ctx,
                    host,
                    egui::Id::new(("desktop_upload_folder", &self.host_name)),
                )
            })
        });
        if let Some(destination) = picker_result {
            self.remote_upload_picker = None;
            if let Some(directory) = destination {
                if let (Some(host), Some(paths)) =
                    (&self.session_host, self.pending_upload_paths.take())
                {
                    self.transfer_upload = true;
                    self.transfer_hidden = false;
                    self.transfer = Some(crate::app::DesktopTransfer::upload_to(
                        host,
                        paths,
                        directory,
                        ctx.clone(),
                    ));
                }
            } else {
                self.pending_upload_paths = None;
            }
        }
        if dismiss_prompt {
            self.clipboard_prompt_dismissed = true;
        }
        if connected && !self.view_only && !dropped.is_empty() {
            if self.transfer.is_none() && clipboard_file_download_progress.is_none() {
                if dropped.iter().any(|path| !path.exists()) {
                    dropped = crate::file_picker::FileDialog::new()
                        .set_title("Choose local files to upload to the SSH PC")
                        .pick_files()
                        .unwrap_or_default();
                }
            }
            if self.transfer.is_none()
                && clipboard_file_download_progress.is_none()
                && !dropped.is_empty()
            {
                self.pending_upload_paths = Some(dropped);
                self.remote_upload_picker = Some(crate::app::DesktopDirectoryPicker::default());
                self.transfer_result = None;
            }
        }
        transfer_overlay
    }
}
