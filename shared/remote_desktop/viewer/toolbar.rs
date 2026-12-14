struct ToolbarActions {
    screen: egui::Rect,
    reload: bool,
    begin_clipboard_download: bool,
    begin_clipboard_upload: bool,
}

const TOOLBAR_BLUE: egui::Color32 = egui::Color32::from_rgb(25, 99, 177);

fn toolbar_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(egui::Color32::from_rgb(17, 19, 23))
        .stroke(egui::Stroke::NONE)
        .rounding(egui::Rounding::same(10.0))
        .inner_margin(egui::Margin::symmetric(8.0, 5.0))
}

fn toolbar_divider(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 22.0), egui::Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), egui::Stroke::new(1.0_f32, egui::Color32::from_gray(57)));
}

fn toolbar_tip(response: egui::Response, text: &str) -> egui::Response {
    let draw = |ui: &mut egui::Ui| {
        ui.set_max_width(235.0);
        ui.label(egui::RichText::new(text).size(11.5));
    };
    response.on_hover_ui(draw).on_disabled_hover_ui(draw)
}

fn toolbar_icon_button(
    ui: &mut egui::Ui,
    icon: &str,
    tooltip: &str,
    enabled: bool,
) -> egui::Response {
    toolbar_tip(ui.add_enabled(
        enabled,
        egui::Button::new(toolbar_icon_text(icon))
            .frame(false)
            .min_size(egui::vec2(32.0, 30.0))
            .rounding(egui::Rounding::same(8.0)),
    ), tooltip)
}

fn toolbar_toggle_button(
    ui: &mut egui::Ui,
    icon: &str,
    tooltip: &str,
    selected: bool,
    enabled: bool,
) -> egui::Response {
    toolbar_tip(ui.add_enabled(
        enabled,
        egui::Button::new(toolbar_icon_text(icon))
            .frame(selected)
            .fill(if selected { TOOLBAR_BLUE } else { egui::Color32::TRANSPARENT })
            .min_size(egui::vec2(32.0, 30.0))
            .rounding(egui::Rounding::same(8.0)),
    ), tooltip)
}

fn toolbar_icon_text(icon: &str) -> egui::RichText {
    egui::RichText::new(icon)
        .family(egui::FontFamily::Proportional)
        .size(17.0)
}

impl Viewer {
    fn show_toolbar(&mut self, ctx: &egui::Context, frame: &ViewerFrame, x11_display: Option<u16>) -> ToolbarActions {
        let connected = frame.connected;
        let fullscreen = ctx
            .input(|input| input.viewport().fullscreen)
            .unwrap_or(self.fullscreen);
        self.fullscreen = fullscreen;
        let pinned = self.toolbar_pinned || !connected;
        let now = Instant::now();
        let screen = toolbar_screen(ctx);
        let visible = self.toolbar_until.is_some_and(|until| until > now);
        let hovered = ctx.pointer_hover_pos().is_some_and(|pos| {
            pos.y <= screen.top() + 5.0 || (visible && self.toolbar_rect.contains(pos))
        });
        if hovered || (visible && ctx.memory(|memory| memory.any_popup_open())) {
            self.toolbar_until = Some(now + Duration::from_secs(2));
        }
        let overlay_until = self.toolbar_until.filter(|until| *until > now);
        if let Some(recorder) = &self.recording {
            let result = match recorder.result.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Recording worker stopped.".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.recording = None;
                self.recording_result = Some(result);
            }
        }
        let mut reload = false;
        let mut begin_clipboard_download = false;
        let mut begin_clipboard_upload = false;
        let toolbar = |ui: &mut egui::Ui| {
            let width = ui.available_width();
            let rates = (self.show_update_rate && connected).then(|| format!(
                "{} {:.1} FPS   {} {}/s   {} {}/s",
                crate::lucide::GAUGE, self.live_fps,
                crate::lucide::DOWNLOAD, crate::sensors::format_bytes(self.download_bytes_per_second as u64),
                crate::lucide::UPLOAD, crate::sensors::format_bytes(self.upload_bytes_per_second as u64),
            ));
            let rate_font = egui::FontId::proportional(11.0);
            let rates_inline = rates.is_some() && width >= 970.0;
            let rate_width = rates.as_ref().filter(|_| rates_inline).map_or(0.0, |rate| {
                ui.painter().layout_no_wrap(rate.clone(), rate_font.clone(), egui::Color32::WHITE).size().x + 16.0
            });
            let controls_width = (width - rate_width).max(0.0);
            let compact = controls_width < 930.0;
            let mut visuals = egui::Visuals::dark();
            for widget in [
                &mut visuals.widgets.noninteractive,
                &mut visuals.widgets.inactive,
                &mut visuals.widgets.hovered,
                &mut visuals.widgets.active,
                &mut visuals.widgets.open,
            ] {
                widget.bg_stroke = egui::Stroke::NONE;
                widget.rounding = egui::Rounding::same(7.0);
            }
            visuals.window_stroke = egui::Stroke::NONE;
            visuals.widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
            visuals.widgets.hovered.weak_bg_fill = egui::Color32::from_gray(43);
            visuals.widgets.active.weak_bg_fill = TOOLBAR_BLUE;
            visuals.selection.bg_fill = TOOLBAR_BLUE;
            *ui.visuals_mut() = visuals;
            let gap = 4.0;
            ui.spacing_mut().item_spacing.x = gap;
            ui.spacing_mut().interact_size.y = 30.0;
            ui.set_min_height(30.0);
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(controls_width, 34.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        egui::ScrollArea::horizontal()
                            .id_salt("remote_desktop_toolbar_controls")
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let status_text = if self.test_pattern {
                                        "Test pattern"
                                    } else if connected {
                                        "Connected"
                                    } else {
                                        "Disconnected"
                                    };
                                    let status_icon = if self.test_pattern {
                                        crate::lucide::IMAGE
                                    } else if connected {
                                        "●"
                                    } else {
                                        crate::lucide::ALERT_TRIANGLE
                                    };
                                    let status_color = if self.test_pattern {
                                        ui.visuals().text_color()
                                    } else if connected {
                                        egui::Color32::from_rgb(52, 211, 153)
                                    } else {
                                        ui.visuals().warn_fg_color
                                    };
                                    let badge = egui::Frame::none()
                                        .fill(if connected && !self.test_pattern { egui::Color32::from_rgb(18, 36, 30) } else { egui::Color32::from_gray(31) })
                                        .rounding(egui::Rounding::same(7.0))
                                        .inner_margin(egui::Margin::symmetric(9.0, 4.0))
                                        .show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new(format!("{status_icon} {status_text}"))
                                                    .size(11.5)
                                                    .strong().color(status_color),
                                            );
                                        });
                                    toolbar_tip(badge.response, &frame.status);
                                    toolbar_divider(ui);
                                    let scaling_menu = ui.scope(|ui| {
                                        ui.visuals_mut().widgets.inactive.weak_bg_fill = egui::Color32::from_gray(29);
                                        egui::ComboBox::from_id_salt("remote_scaling")
                                        .selected_text(format!("{} {}", crate::lucide::MAXIMIZE, scale_label(self.scaling)))
                                        .width(if compact { 60.0 } else { 74.0 })
                                        .show_ui(ui, |ui| {
                                            for scale in [Scaling::Fit, Scaling::Native, Scaling::Fill] {
                                                ui.selectable_value(&mut self.scaling, scale, scale_label(scale));
                                            }
                                        })
                                    }).inner;
                                    toolbar_tip(scaling_menu.response, "Change how the remote display fits this window");
                                    self.keyboard_toolbar(ui, connected);
                                    if frame.finished {
                                        if let Some(host) = &self.session_host {
                                            if ui.button("Edit settings").clicked() {
                                                let mut output = std::io::stdout().lock();
                                                if writeln!(output, "{}", super::session::EDIT_SETTINGS)
                                                    .and_then(|()| output.flush())
                                                    .is_err()
                                                {
                                                    self.clipboard_notice =
                                                        Some((Instant::now(), "Could not open settings".into()));
                                                }
                                            }
                                            if ui.button("Retry").clicked() {
                                                self.connection = Some(start_connection(
                                                    host.clone(),
                                                    &self.config_path,
                                                    &self.rdp_options,
                                                    self.protocol,
                                                    if self.dynamic_resize {
                                                        self.last_window_size
                                                    } else {
                                                        None
                                                    },
                                                    None,
                                                    ctx,
                                                ));
                                                self.texture = None;
                                                ctx.request_repaint();
                                            }
                                        }
                                    }
                                    if toolbar_toggle_button(
                                        ui,
                                        crate::lucide::ACTIVITY,
                                        "Show remote update rates",
                                        self.show_update_rate,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        self.show_update_rate = !self.show_update_rate;
                                        ctx.request_repaint();
                                    }
                                    self.show_statistics_menu(ui, ctx, frame);
                                    let incoming_audio = self.connection.as_ref().and_then(|connection| {
                                        let connection = connection.lock().unwrap();
                                        (connection.audio_status.is_some() || frame.rdp_playback_status.enabled())
                                            .then(|| connection.incoming_audio_muted.clone())
                                    });
                                    let audio_enabled = incoming_audio.as_ref().is_some_and(|muted| !muted.load(Ordering::Relaxed));
                                    let (audio_icon, audio_tip) = match (connected && incoming_audio.is_some(), audio_enabled) {
                                        (false, _) => (crate::lucide::VOLUME_X, "Incoming audio is unavailable. Enable playback in the connection settings and reconnect."),
                                        (true, true) => (crate::lucide::VOLUME_2, "Mute incoming audio"),
                                        (true, false) => (crate::lucide::VOLUME_X, "Unmute incoming audio"),
                                    };
                                    if toolbar_toggle_button(ui, audio_icon, audio_tip, connected && audio_enabled,
                                        connected && incoming_audio.is_some()).clicked()
                                    {
                                        if let Some(muted) = incoming_audio {
                                            muted.store(audio_enabled, Ordering::Relaxed);
                                        }
                                    }
                                    self.show_resolution_menu(ui, connected, &mut reload);
                                    if toolbar_icon_button(
                                        ui,
                                        if fullscreen { crate::lucide::MINIMIZE } else { crate::lucide::MAXIMIZE },
                                        if fullscreen { "Exit fullscreen" } else { "Enter fullscreen" },
                                        true,
                                    )
                                    .clicked()
                                    {
                                        self.fullscreen = !fullscreen;
                                        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
                                    }
                                    toolbar_divider(ui);
                                    let transfer_in_toolbar = self.transfer.is_some()
                                        || frame.clipboard_file_download_progress.is_some()
                                        || (self.transfer_hidden && self.transfer_result.is_some());
                                    for (upload, icon, default_tip, can_start, start) in [
                                        (
                                            false,
                                            crate::lucide::DOWNLOAD,
                                            "Download copied remote files",
                                            self.receive_clipboard && frame.remote_clipboard_offer.1 > 0,
                                            &mut begin_clipboard_download,
                                        ),
                                        (
                                            true,
                                            crate::lucide::UPLOAD,
                                            "Upload files to an SSH destination folder",
                                            self.send_clipboard,
                                            &mut begin_clipboard_upload,
                                        ),
                                    ] {
                                        let show_progress = transfer_in_toolbar && self.transfer_upload == upload;
                                        if toolbar_tip(ui.add_enabled(
                                            show_progress || (!transfer_in_toolbar && connected && !self.view_only && can_start),
                                            egui::Button::new(toolbar_icon_text(icon))
                                                .fill(if show_progress { TRANSFER_ACCENT_BG } else { egui::Color32::from_gray(23) })
                                                .min_size(egui::vec2(32.0, 30.0))
                                                .rounding(8.0),
                                        ), if show_progress { "Show file transfer" } else { default_tip }).clicked() {
                                            if show_progress {
                                                self.transfer_hidden = false;
                                            } else {
                                                *start = true;
                                            }
                                        }
                                    }
                                    toolbar_divider(ui);
                                    self.clipboard_toolbar(ui, ctx, connected, frame.connected_since, x11_display);
                                    self.show_capture_controls(ui, ctx, connected);
                                    self.show_send_keys_menu(ui, connected);
                                    let view_only_response = toolbar_toggle_button(
                                        ui,
                                        if self.view_only { crate::lucide::EYE } else { crate::lucide::EYE_OFF },
                                        if self.view_only { "Disable view-only mode" } else { "Enable view-only mode" },
                                        self.view_only,
                                        connected,
                                    );
                                    if view_only_response.clicked() {
                                        self.view_only = !self.view_only;
                                        self.sync_outgoing_images();
                                        #[cfg(any(target_os = "linux", target_os = "windows"))]
                                        {
                                            self.native_keyboard.take();
                                            self.native_keyboard_attempted = false;
                                        }
                                        if let Some(connection) = &self.connection {
                                            let connection = connection.lock().unwrap();
                                            if self.view_only {
                                                self.capture
                                                    .release(|event| connection.send_input(event));
                                            } else {
                                                self.capture.set_keyboard_capture(true, |_| {});
                                            }
                                        }
                                    }
                                    toolbar_divider(ui);
                                    if connected {
                                        let label = if self.toolbar_pinned { "Unpin" } else { "Pin" };
                                        if ui
                                            .add(
                                                egui::Button::new(label)
                                                    .fill(if self.toolbar_pinned { TOOLBAR_BLUE } else { egui::Color32::from_gray(28) })
                                                    .min_size(egui::vec2(58.0, 30.0))
                                                    .rounding(egui::Rounding::same(8.0)),
                                            )
                                            .hover_tip(if self.toolbar_pinned {
                                                "Unpin toolbar"
                                            } else {
                                                "Keep toolbar visible"
                                            })
                                            .clicked()
                                        {
                                            self.toolbar_pinned = !self.toolbar_pinned;
                                            self.toolbar_until = Some(now + Duration::from_secs(2));
                                            ctx.request_repaint();
                                        }
                                    }
                                    if toolbar_toggle_button(ui, crate::lucide::REFRESH_CW, "Reload remote desktop",
                                        false, connected || frame.finished).clicked()
                                    {
                                        reload = true;
                                    }
                                    if toolbar_tip(ui.add(
                                        egui::Button::new(toolbar_icon_text(crate::lucide::LOG_OUT)
                                            .color(egui::Color32::from_rgb(248, 103, 102)))
                                            .fill(egui::Color32::from_gray(37))
                                            .rounding(egui::Rounding::same(7.0))
                                            .min_size(egui::vec2(30.0, 28.0)),
                                    ), "Disconnect remote desktop")
                                    .clicked()
                                    {
                                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                    }
                                });
                            });
                    },
                );
                if rates_inline {
                    toolbar_divider(ui);
                    if let Some(rate) = &rates {
                        ui.label(egui::RichText::new(rate).font(rate_font.clone()).color(egui::Color32::GRAY));
                    }
                }
            });
            if let Some(rate) = rates.filter(|_| !rates_inline) {
                ui.label(egui::RichText::new(rate).font(rate_font).color(egui::Color32::GRAY));
            }
        };
        if pinned {
            egui::TopBottomPanel::top("viewer_tools")
                .frame(
                    egui::Frame::none()
                        .fill(ctx.style().visuals.panel_fill)
                        .inner_margin(egui::Margin::symmetric(4.0, 3.0)),
                )
                .show(ctx, |ui| { toolbar_frame().show(ui, toolbar); });
        } else if let Some(until) = overlay_until {
            ctx.request_repaint_after(until - now);
            self.toolbar_rect = egui::Area::new(egui::Id::new("floating_viewer_tools"))
                .fixed_pos(screen.left_top())
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    ui.set_max_width(screen.width());
                    toolbar_frame().show(ui, toolbar);
                })
                .response
                .rect;
        }
        ToolbarActions { screen, reload, begin_clipboard_download, begin_clipboard_upload }
    }
}

fn scale_label(scale: Scaling) -> &'static str {
    match scale {
        Scaling::Fit => "Fit",
        Scaling::Native => "100%",
        Scaling::Fill => "Fill",
    }
}
