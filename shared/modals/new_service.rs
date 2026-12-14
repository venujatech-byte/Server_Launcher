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
