// ═════════════════════════════════════════════════════════════════════════════
// SAVED COMMAND MODAL (Create / Edit Custom Command)
// ═════════════════════════════════════════════════════════════════════════════
pub fn render_command_modal(
    ctx: &Context,
    state: &mut CommandModalState,
    palette: &ThemePalette,
) -> Option<SavedCommand> {
    if !state.open {
        return None;
    }
    if ctx.input(|input| input.key_pressed(Key::Escape)) {
        state.open = false;
        return None;
    }
    let mut result = None;
    let title = if state.is_edit {
        "Edit command"
    } else {
        "Save command"
    };
    let screen = ctx.screen_rect();
    let modal_w = 520.0_f32.min((screen.width() - 64.0).max(200.0));
    let max_h = 480.0_f32.min((screen.height() - 96.0).max(200.0));
    let mut window_open = state.open;
    let mut is_open = state.open;
    let dialog_id = egui::Id::new("command_modal_dialog");
    modal_backdrop(ctx, dialog_id);
    Window::new(RichText::new(title).size(17.0).strong())
        .id(dialog_id)
        .order(egui::Order::Foreground)
        .open(&mut window_open)
        .collapsible(false).resizable(false).movable(true)
        .default_pos(screen.center()).pivot(egui::Align2::CENTER_CENTER)
        .min_width(modal_w).max_width(modal_w)
        .fixed_size(egui::vec2(modal_w, max_h))
        .frame(egui::Frame::none().fill(palette.bg_card).stroke(Stroke::NONE)
            .rounding(Rounding::same(14.0))
            .shadow(egui::epaint::Shadow { offset: egui::vec2(0.0, 4.0), blur: 16.0, spread: 0.0, color: Color32::from_black_alpha(120) })
            .inner_margin(egui::Margin::same(18.0)))
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.spacing_mut().interact_size.y = 26.0;
            ui.spacing_mut().button_padding = egui::vec2(10.0, 4.0);
            ui.style_mut().text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(12.0));
            ui.style_mut().text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(11.5));
            ui.style_mut().text_styles.insert(egui::TextStyle::Monospace, egui::FontId::monospace(11.5));
            ui.visuals_mut().widgets.inactive.weak_bg_fill = palette.bg_button;
            ui.label(RichText::new("Keep a command ready to run again.").size(11.5).color(palette.text_muted));
            if let Some(error) = &state.error {
                ui.label(RichText::new(error).size(11.5).color(palette.danger));
            }
            ui.add_space(8.0);
            let body_height = (ui.available_height() - 40.0 - 2.0 * ui.spacing().item_spacing.y).max(0.0);
            egui::ScrollArea::vertical().id_salt(("command_modal_body", &state.id))
                .max_height(body_height).auto_shrink([false, false]).drag_to_scroll(false)
                .show(ui, |ui| {
                    // Command name
                    ui.label(RichText::new("Name *").size(12.0).strong());
                    ui.add(egui::TextEdit::singleline(&mut state.name).text_color(palette.text_secondary)
                        .margin(egui::vec2(8.0, 6.0)).min_size(egui::vec2(0.0, 30.0))
                        .clip_text(true).desired_width(ui.available_width())
                        .hint_text(RichText::new("e.g. Git status or disk usage").color(palette.text_muted)));
                    ui.add_space(8.0);
                    // Category and host scope stack when two columns cannot fit.
                    let columns = if ui.available_width() >= 420.0 { 2 } else { 1 };
                    ui.columns(columns, |cols| {
                        cols[0].vertical(|ui| {
                            ui.label(RichText::new("Category").size(12.0).strong());
                            ui.add(egui::TextEdit::singleline(&mut state.category).text_color(palette.text_secondary)
                                .margin(egui::vec2(8.0, 6.0)).min_size(egui::vec2(0.0, 30.0))
                                .clip_text(true).desired_width(ui.available_width())
                                .hint_text(RichText::new("General").color(palette.text_muted)));
                        });
                        cols[columns - 1].vertical(|ui| {
                            ui.label(RichText::new("Scope").size(12.0).strong());
                            let scope = state.host_id.as_ref().map_or_else(|| "Local PC".to_string(), |host| format!("Host: {}", host));
                            egui::Frame::none().fill(palette.bg_subtle).rounding(Rounding::same(8.0))
                                .inner_margin(egui::Margin::symmetric(8.0, 6.0)).show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.add(egui::Label::new(RichText::new(&scope).size(12.0).color(palette.text_secondary)).truncate()).hover_tip(&scope);
                                });
                        });
                    });
                    ui.add_space(8.0);
                    // Command string
                    ui.label(RichText::new("Command *").size(12.0).strong());
                    ui.add(egui::TextEdit::multiline(&mut state.command).code_editor()
                        .font(egui::TextStyle::Monospace).text_color(palette.text_secondary)
                        .margin(egui::vec2(8.0, 6.0)).min_size(egui::vec2(0.0, 64.0))
                        .desired_rows(3).desired_width(ui.available_width())
                        .hint_text(RichText::new("e.g. git status").color(palette.text_muted)));
                    ui.add_space(8.0);
                    // Description
                    ui.label(RichText::new("Description (optional)").size(12.0).strong());
                    ui.add(egui::TextEdit::singleline(&mut state.description).text_color(palette.text_secondary)
                        .margin(egui::vec2(8.0, 6.0)).min_size(egui::vec2(0.0, 30.0))
                        .clip_text(true).desired_width(ui.available_width())
                        .hint_text(RichText::new("What does this command do?").color(palette.text_muted)));
                    ui.add_space(8.0);
                    // External terminal option
                    egui::Frame::none().fill(palette.bg_subtle).rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.checkbox(&mut state.run_in_terminal,
                                RichText::new("Run in an external terminal").size(11.5).color(palette.text_primary))
                                .hover_tip("Required for full-screen terminal tools such as top, htop and vim.");
                            ui.label(RichText::new("Use for interactive tools such as htop, vim or nano.").size(10.5).color(palette.text_muted));
                        });
                });
            ui.add_space(10.0);
            // Action buttons stay outside the scrolling form.
            ui.horizontal(|ui| {
                ui.set_min_height(30.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save = egui::Button::new(RichText::new(format!("{} Save command", crate::lucide::SAVE)).size(11.5).color(palette.accent_text))
                        .fill(palette.accent).stroke(Stroke::NONE).rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(112.0, 30.0));
                    if ui.add(save).clicked() {
                        if state.name.trim().is_empty() {
                            state.error = Some("Command name cannot be empty".to_string());
                        } else if state.command.trim().is_empty() {
                            state.error = Some("Command string cannot be empty".to_string());
                        } else {
                            result = Some(SavedCommand {
                                id: state.id.clone(), name: state.name.trim().to_string(), command: state.command.trim().to_string(),
                                description: state.description.trim().to_string(),
                                category: if state.category.trim().is_empty() { "General".to_string() } else { state.category.trim().to_string() },
                                host_id: state.host_id.clone(), run_in_terminal: state.run_in_terminal,
                            });
                            state.open = false;
                            is_open = false;
                        }
                    }
                    let cancel = egui::Button::new(RichText::new("Cancel").size(11.5).color(palette.text_secondary))
                        .fill(palette.bg_button).stroke(Stroke::NONE).rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(76.0, 30.0));
                    if ui.add(cancel).clicked() { is_open = false; }
                });
            });
        });
    if !window_open || !is_open {
        state.open = false;
    }
    result
}

// ═════════════════════════════════════════════════════════════════════════════
// SYSTEMD SERVICE CREATION MODAL
// ═════════════════════════════════════════════════════════════════════════════
#[derive(Debug, Clone, Default)]
pub struct NewServiceModalState {
    pub open: bool,
    pub def: NewServiceDefinition,
    pub error: Option<String>,
}

impl NewServiceModalState {
    pub fn open(&mut self) {
        self.open = true;
        self.def = NewServiceDefinition::default();
        self.error = None;
    }
}

pub fn render_new_service_modal(
    ctx: &Context,
    state: &mut NewServiceModalState,
    palette: &ThemePalette,
) -> Option<NewServiceDefinition> {
    if !state.open {
        return None;
    }
    if ctx.input(|input| input.key_pressed(Key::Escape)) {
        state.open = false;
        return None;
    }

    let screen = ctx.screen_rect();
    let size = editor_dialog_size(screen);
    let mut window_open = state.open;
    let mut result = None;
    let dialog_id = egui::Id::new("new_systemd_service_modal_dialog");
    modal_backdrop(ctx, dialog_id);
    Window::new(RichText::new("New systemd service").size(14.0).strong())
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
                .fill(palette.bg_main)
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
            kit::apply_text_styles(ui);
            ui.set_width(size.x);
            ui.set_min_height(size.y);
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
            ui.spacing_mut().interact_size.y = 29.0;
            ui.spacing_mut().button_padding = egui::vec2(9.0, 4.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("Configure a service, then create and enable its unit.")
                        .color(palette.text_muted),
                );
            });
            ui.add_space(4.0);

            let body_height = (ui.available_height() - 51.0).max(40.0);
            let (_, viewport) = ui.allocate_space(egui::vec2(size.x, body_height));
            let mut body = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("new_service_body")
                    .max_rect(viewport)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            body.set_clip_rect(ui.clip_rect().intersect(viewport));
            egui::ScrollArea::vertical()
                .id_salt("new_service_form")
                .max_height(body_height)
                .auto_shrink([false, false])
                .drag_to_scroll(false)
                .show(&mut body, |ui| {
                    let def = &mut state.def;
                    kit::card(
                        ui,
                        palette,
                        crate::lucide::SERVER,
                        "Service details",
                        |ui| {
                            kit::two_fields(
                                ui,
                                |ui| {
                                    kit::field_label(ui, "Service unit name", true, palette);
                                    kit::text_field(
                                        ui,
                                        &mut def.name,
                                        "my-app.service",
                                        false,
                                        palette,
                                    );
                                },
                                |ui| {
                                    kit::field_label(ui, "Description", false, palette);
                                    kit::text_field(
                                        ui,
                                        &mut def.description,
                                        "My background service",
                                        false,
                                        palette,
                                    );
                                },
                            );
                            ui.add_space(4.0);
                            kit::two_fields(
                                ui,
                                |ui| {
                                    kit::select_field(
                                        ui,
                                        palette,
                                        "Scope",
                                        &mut def.is_user,
                                        &[(true, "User (--user)"), (false, "System")],
                                        None,
                                    );
                                },
                                |ui| {
                                    let policies = ["always", "on-failure", "no"]
                                        .map(|policy| (policy.to_owned(), policy));
                                    kit::select_field(
                                        ui,
                                        palette,
                                        "Restart policy",
                                        &mut def.restart,
                                        &policies,
                                        None,
                                    );
                                },
                            );
                            ui.add_space(4.0);
                            kit::field_label(ui, "ExecStart", true, palette);
                            server_code_field(
                                ui,
                                &mut def.exec_start,
                                "/usr/bin/python3 /home/user/app/server.py",
                                palette,
                            );
                            ui.add_space(4.0);
                            kit::field_label(ui, "Working directory (optional)", false, palette);
                            server_code_field(ui, &mut def.working_dir, "/home/user/app", palette);
                            ui.add_space(4.0);
                            kit::field_label(ui, "Environment (optional)", false, palette);
                            server_code_field(
                                ui,
                                &mut def.environment,
                                "PORT=8080 NODE_ENV=production",
                                palette,
                            );
                            ui.add_space(4.0);
                            egui::CollapsingHeader::new(
                                RichText::new("Preview unit file").color(palette.text_secondary),
                            )
                            .id_salt("new_service_preview")
                            .show(ui, |ui| {
                                let preview = def.generate_service_content();
                                egui::Frame::none()
                                    .fill(palette.bg_input)
                                    .rounding(Rounding::same(9.0))
                                    .inner_margin(egui::Margin::same(8.0))
                                    .show(ui, |ui| {
                                        egui::ScrollArea::vertical()
                                            .id_salt("new_service_preview_scroll")
                                            .max_height(140.0)
                                            .drag_to_scroll(false)
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::TextEdit::multiline(
                                                        &mut preview.as_str(),
                                                    )
                                                    .frame(false)
                                                    .font(egui::TextStyle::Monospace)
                                                    .text_color(palette.text_secondary)
                                                    .desired_rows(6)
                                                    .desired_width(ui.available_width()),
                                                );
                                            });
                                    });
                            });
                        },
                    );
                });

            if let Some(error) = &state.error {
                ui.add_sized(
                    [size.x, 13.0],
                    egui::Label::new(RichText::new(error).color(palette.danger))
                        .truncate()
                        .halign(egui::Align::Min),
                )
                .on_hover_text(error);
            } else {
                ui.allocate_space(egui::vec2(size.x, 13.0));
            }
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let create = ui.add(
                        egui::Button::new(
                            RichText::new(format!(
                                "{} Create & enable",
                                crate::lucide::PLAY_FILLED
                            ))
                            .size(12.0)
                            .strong()
                            .color(palette.accent_text),
                        )
                        .fill(palette.accent)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(126.0, 29.0)),
                    );
                    kit::focus_ring(ui, palette, &create, create.rect, 8.0);
                    if create.clicked() {
                        if state.def.name.trim().is_empty() {
                            state.error = Some("Service name cannot be empty".to_owned());
                        } else if state.def.exec_start.trim().is_empty() {
                            state.error = Some("ExecStart cannot be empty".to_owned());
                        } else {
                            result = Some(state.def.clone());
                            state.open = false;
                        }
                    }
                    let cancel = kit::secondary_button(ui, "Cancel", palette);
                    kit::focus_ring(ui, palette, &cancel, cancel.rect, 8.0);
                    if cancel.clicked() {
                        state.open = false;
                    }
                });
            });
        });

    state.open &= window_open;
    result
}

#[derive(Debug, Clone, Default)]
pub struct RemoteStartServerModalState {
    pub open: bool,
    pub host_id: String,
    pub host_name: String,
    pub name: String,
    pub port: String,
    pub command: String,
    pub cwd: String,
    pub error: Option<String>,
}

impl RemoteStartServerModalState {
    pub fn open_for_host(&mut self, host: &crate::config::SshRemoteHost) {
        self.open = true;
        self.host_id = host.id.clone();
        self.host_name = host.name.clone();
        self.name.clear();
        self.port.clear();
        self.command.clear();
        self.cwd = host.remote_cwd.clone();
        self.error = None;
    }
}

#[derive(Debug, Clone)]
pub struct RemoteStartServerRequest {
    pub host_id: String,
    pub name: String,
    pub port: Option<u16>,
    pub command: String,
    pub cwd: String,
}
