pub fn render_remote_start_server_modal(
    ctx: &Context,
    state: &mut RemoteStartServerModalState,
    palette: &ThemePalette,
) -> Option<RemoteStartServerRequest> {
    if !state.open {
        return None;
    }

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.open = false;
        return None;
    }

    let mut result = None;
    let title = "Start Remote Server";
    let screen = ctx.screen_rect();
    let modal_w = 480.0_f32.min((screen.width() - 48.0).max(200.0));
    let max_h = 500.0_f32.min((screen.height() - 60.0).max(200.0));
    let mut window_open = state.open;
    let mut is_open = state.open;
    let dialog_id = egui::Id::new("remote_start_server_modal_dialog");
    modal_backdrop(ctx, dialog_id);
    Window::new(RichText::new(title).size(17.0).strong())
        .id(dialog_id)
        .order(egui::Order::Foreground)
        .open(&mut window_open)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .default_pos(screen.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_size(egui::vec2(modal_w, max_h))
        .frame(
            egui::Frame::none()
                .fill(palette.bg_card)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(14.0))
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 4.0),
                    blur: 16.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(120),
                })
                .inner_margin(egui::Margin::same(18.0)),
        )
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            ui.spacing_mut().interact_size.y = 24.0;
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
            ui.spacing_mut().button_padding = egui::vec2(8.0, 3.0);
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(12.0));
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(11.5));
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Monospace, egui::FontId::monospace(11.5));
            ui.visuals_mut().widgets.inactive.weak_bg_fill = palette.bg_button;
            ui.visuals_mut().widgets.inactive.bg_fill = palette.bg_button;
            ui.visuals_mut().widgets.hovered.weak_bg_fill = palette.bg_card_active;
            ui.visuals_mut().widgets.active.weak_bg_fill = palette.accent_subtle;
            ui.add_space(4.0);

            egui::ScrollArea::vertical()
                .id_salt("remote_start_form")
                .auto_shrink([false, false])
                .min_scrolled_height((max_h - 100.0).max(80.0))
                .max_height((max_h - 100.0).max(80.0))
                .show(ui, |ui| {
                    // Subtitle: Target host info
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Target Host:")
                                .size(11.0)
                                .color(palette.text_muted),
                        );
                        egui::Frame::none()
                            .fill(palette.accent_subtle)
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(&state.host_name)
                                        .size(11.0)
                                        .strong()
                                        .color(palette.accent),
                                );
                            });
                    });
                    ui.add_space(4.0);

                    if let Some(ref err) = state.error {
                        egui::Frame::none()
                            .fill(palette.danger_subtle)
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} {}",
                                        crate::lucide::ALERT_TRIANGLE,
                                        err
                                    ))
                                    .size(11.0)
                                    .color(palette.danger),
                                );
                            });
                        ui.add_space(4.0);
                    }

                    // Server Name
                    ui.label(
                        RichText::new("Server / Service Name:")
                            .size(11.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.name)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .hint_text(
                                RichText::new("e.g. web-app, node-backend, nginx")
                                    .color(palette.text_muted),
                            )
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(4.0);

                    // Port (optional)
                    ui.label(
                        RichText::new("Port (optional):")
                            .size(11.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.port)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .hint_text(RichText::new("e.g. 8080 or 3000").color(palette.text_muted))
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(4.0);

                    // Command
                    ui.label(
                        RichText::new("Launch Command:")
                            .size(11.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.command)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .hint_text(
                                RichText::new("e.g. python3 -m http.server 8080 or npm run dev")
                                    .color(palette.text_muted),
                            )
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(4.0);

                    // Working directory
                    ui.label(
                        RichText::new("Working Directory:")
                            .size(11.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.cwd)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .hint_text(
                                RichText::new("e.g. /var/www or ~/projects/app")
                                    .color(palette.text_muted),
                            )
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(14.0);
                });
            // Buttons
            ui.horizontal(|ui| {
                let btn_cancel = egui::Button::new(
                    RichText::new("Cancel")
                        .size(12.0)
                        .color(palette.text_secondary),
                )
                .fill(palette.bg_button)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(8.0))
                .min_size(egui::vec2(75.0, 28.0));
                if ui.add(btn_cancel).clicked() {
                    state.open = false;
                    is_open = false;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn_start = egui::Button::new(
                        RichText::new(format!("{} Start Server", crate::lucide::PLAY))
                            .size(12.0)
                            .strong()
                            .color(palette.accent_text),
                    )
                    .fill(palette.accent)
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(120.0, 28.0));

                    if ui.add(btn_start).clicked() {
                        let cmd_trimmed = state.command.trim();
                        if cmd_trimmed.is_empty() {
                            state.error = Some("Launch Command cannot be empty".to_string());
                        } else {
                            let name = if state.name.trim().is_empty() {
                                if let Ok(p) = state.port.trim().parse::<u16>() {
                                    format!("port_{}", p)
                                } else {
                                    cmd_trimmed
                                        .split_whitespace()
                                        .next()
                                        .unwrap_or("remote_server")
                                        .to_string()
                                }
                            } else {
                                state.name.trim().to_string()
                            };

                            let parsed_port = state.port.trim().parse::<u16>().ok();

                            result = Some(RemoteStartServerRequest {
                                host_id: state.host_id.clone(),
                                name,
                                port: parsed_port,
                                command: cmd_trimmed.to_string(),
                                cwd: state.cwd.trim().to_string(),
                            });
                            state.open = false;
                            is_open = false;
                        }
                    }
                });
            });
        });

    if !is_open || !window_open {
        state.open = false;
    }

    result
}
