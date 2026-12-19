pub fn render_script_modal(
    ctx: &Context,
    state: &mut ScriptModalState,
    palette: &ThemePalette,
) -> Option<CustomScript> {
    if !state.open {
        return None;
    }
    if ctx.input(|input| input.key_pressed(Key::Escape)) {
        state.open = false;
        return None;
    }
    let mut result = None;
    let title = if state.is_edit {
        "Edit script"
    } else {
        "New script"
    };
    let screen = ctx.screen_rect();
    let size = editor_dialog_size(screen);
    let mut window_open = state.open;
    let mut is_open = state.open;
    let dialog_id = egui::Id::new("script_modal_dialog");
    modal_backdrop(ctx, dialog_id);
    Window::new(RichText::new(title).size(14.0).strong())
        .id(dialog_id)
        .order(egui::Order::Foreground)
        .open(&mut window_open)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .default_pos(screen.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_size(size)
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
                .inner_margin(egui::Margin::symmetric(16.0, 10.0)),
        )
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            ui.set_width(size.x);
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
            ui.spacing_mut().interact_size.y = 26.0;
            ui.spacing_mut().button_padding = egui::vec2(10.0, 4.0);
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
            ui.label(
                RichText::new("Save a reusable script for this host.")
                    .size(11.5)
                    .color(palette.text_muted),
            );
            ui.add_space(4.0);
            let body_height = (ui.available_height() - 37.0).max(40.0);
            let (_, viewport) = ui.allocate_space(egui::vec2(size.x, body_height));
            let mut body = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("script_form")
                    .max_rect(viewport)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            body.set_clip_rect(ui.clip_rect().intersect(viewport));
            egui::ScrollArea::vertical()
                .id_salt(("script_modal_body", &state.id))
                .max_height(body_height)
                .auto_shrink([false, false])
                .drag_to_scroll(false)
                .show(&mut body, |ui| {
                    if let Some(error) = &state.error {
                        ui.label(RichText::new(error).size(11.5).color(palette.danger));
                    }
                    // Script name and interpreter use the same field sizing as the server form.
                    ui.label(RichText::new("Script name *").size(12.0).strong());
                    ui.add(
                        egui::TextEdit::singleline(&mut state.name)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .min_size(egui::vec2(0.0, 30.0))
                            .clip_text(true)
                            .desired_width(ui.available_width())
                            .hint_text(
                                RichText::new("e.g. Health check or database backup")
                                    .color(palette.text_muted),
                            ),
                    );
                    ui.add_space(4.0);
                    // Shell / interpreter selection preserves the saved interpreter when editing.
                    ui.horizontal(|ui| {
                        ui.set_min_height(30.0);
                        ui.label(RichText::new("Interpreter").size(12.0).strong());
                        egui::ComboBox::from_id_salt("script_shell_combo")
                            .selected_text(
                                RichText::new(&state.shell).color(palette.text_secondary),
                            )
                            .width(160.0_f32.min(ui.available_width().max(0.0)))
                            .show_ui(ui, |ui| {
                                if cfg!(windows) && state.host_id.is_none() {
                                    for shell in ["powershell.exe", "pwsh", "cmd.exe", "python"] {
                                        ui.selectable_value(
                                            &mut state.shell,
                                            shell.to_string(),
                                            shell,
                                        );
                                    }
                                }
                                for shell in ["bash", "sh", "python3", "zsh"] {
                                    ui.selectable_value(&mut state.shell, shell.to_string(), shell);
                                }
                            });
                    });
                    ui.add_space(4.0);
                    // The directory gets a full row so long paths cannot displace Browse.
                    ui.label(RichText::new("Working directory").size(12.0).strong());
                    ui.horizontal(|ui| {
                        let width =
                            (ui.available_width() - 76.0 - ui.spacing().item_spacing.x).max(0.0);
                        ui.add_sized(
                            [width, 30.0],
                            egui::TextEdit::singleline(&mut state.cwd)
                                .text_color(palette.text_secondary)
                                .font(egui::TextStyle::Monospace)
                                .margin(egui::vec2(8.0, 6.0))
                                .min_size(egui::vec2(0.0, 30.0))
                                .clip_text(true)
                                .hint_text(
                                    RichText::new("Optional · current directory")
                                        .color(palette.text_muted),
                                ),
                        );
                        let browse = egui::Button::new(
                            RichText::new("Browse…")
                                .size(11.5)
                                .color(palette.text_secondary),
                        )
                        .fill(palette.bg_button)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0));
                        if ui.add_sized([76.0, 30.0], browse).clicked() {
                            if let Some(path) = crate::file_picker::FileDialog::new().pick_folder() {
                                state.cwd = path.to_string_lossy().into_owned();
                            }
                        }
                    });
                    ui.add_space(4.0);
                    // Startup behaviour stays explicit and separate from the code editor.
                    egui::Frame::none()
                        .fill(palette.bg_subtle)
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.checkbox(
                                &mut state.autostart,
                                RichText::new("Run automatically")
                                    .size(11.5)
                                    .color(palette.text_primary),
                            );
                            ui.label(
                                RichText::new(
                                    "Run when the launcher opens or connects to this host.",
                                )
                                .size(10.5)
                                .color(palette.text_muted),
                            );
                        });
                    ui.add_space(4.0);
                    ui.label(RichText::new("Script content *").size(12.0).strong());
                    let editor_height = (body_height - 245.0).clamp(90.0, 180.0);
                    egui::Frame::none()
                        .fill(palette.terminal_bg)
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt(("script_modal_editor", &state.id))
                                .min_scrolled_height(editor_height)
                                .max_height(editor_height)
                                .auto_shrink([false, false])
                                .drag_to_scroll(false)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut state.script_body)
                                            .code_editor()
                                            .text_color(palette.text_secondary)
                                            .frame(false)
                                            .hint_text(
                                                RichText::new("Enter your script…")
                                                    .color(palette.text_muted),
                                            )
                                            .desired_rows(1)
                                            .desired_width(ui.available_width())
                                            .min_size(egui::vec2(0.0, editor_height)),
                                    );
                                });
                        });
                });
            ui.add_space(4.0);
            // Save and Cancel stay outside the scrolling form.
            ui.horizontal(|ui| {
                ui.set_min_height(30.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save = egui::Button::new(
                        RichText::new(format!("{} Save script", crate::lucide::SAVE))
                            .size(11.5)
                            .color(palette.accent_text),
                    )
                    .fill(palette.accent)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(104.0, 30.0));
                    if ui.add(save).clicked() {
                        if state.name.trim().is_empty() {
                            state.error = Some("Script name cannot be empty".to_string());
                        } else if state.script_body.trim().is_empty() {
                            state.error = Some("Script body cannot be empty".to_string());
                        } else {
                            result = Some(CustomScript {
                                id: state.id.clone(),
                                name: state.name.trim().to_string(),
                                script: state.script_body.clone(),
                                shell: state.shell.trim().to_string(),
                                cwd: state.cwd.trim().to_string(),
                                autostart: state.autostart,
                                host_id: state.host_id.clone(),
                            });
                            state.open = false;
                            is_open = false;
                        }
                    }
                    let cancel = egui::Button::new(
                        RichText::new("Cancel")
                            .size(11.5)
                            .color(palette.text_secondary),
                    )
                    .fill(palette.bg_button)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(76.0, 30.0));
                    if ui.add(cancel).clicked() {
                        is_open = false;
                    }
                });
            });
        });
    if !window_open || !is_open {
        state.open = false;
    }
    result
}
