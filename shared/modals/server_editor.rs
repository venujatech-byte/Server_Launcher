fn editor_dialog_size(screen: egui::Rect) -> egui::Vec2 {
    egui::vec2(
        528.0_f32.min((screen.width() - 56.0).max(200.0)),
        440.0_f32.min((screen.height() - 88.0).max(200.0)),
    )
}

pub fn render_add_edit_modal(
    ctx: &Context,
    state: &mut AddEditModalState,
    palette: &ThemePalette,
) -> ModalAction {
    if !state.open {
        return ModalAction::None;
    }
    if ctx.input(|input| input.key_pressed(Key::Escape)) {
        state.open = false;
        return ModalAction::None;
    }

    let title = if state.is_edit {
        "Edit Server"
    } else {
        "Add Server"
    };
    let screen = ctx.screen_rect();
    let egui::Vec2 { x: width, y: height } = editor_dialog_size(screen);
    let mut window_open = state.open;
    let mut action = ModalAction::None;
    let dialog_id = egui::Id::new("add_edit_server_modal_window");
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
        .fixed_size(egui::vec2(width, height))
        .frame(
            egui::Frame::none()
                .fill(palette.bg_main)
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
            kit::apply_text_styles(ui);
            ui.set_width(width);
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
            ui.spacing_mut().interact_size.y = 29.0;
            ui.spacing_mut().button_padding = egui::vec2(9.0, 4.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(if state.is_edit {
                        "Update this server's command and launch settings."
                    } else {
                        "Choose a project and its start command. Required fields are marked *."
                    })
                    .size(11.0)
                    .color(palette.text_muted),
                );
            });
            ui.add_space(5.0);
            kit::segmented_track(palette)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let tab_width = ((ui.available_width() - 16.0) / 5.0).max(0.0);
                        for (tab, label, count) in [
                            (ServerFormTab::General, "General", 0),
                            (ServerFormTab::Launch, "Launch", 0),
                            (ServerFormTab::Advanced, "Advanced", 0),
                            (ServerFormTab::Actions, "Actions", state.actions.len()),
                            (ServerFormTab::Links, "Links", state.links.len()),
                        ] {
                            let active = state.tab == tab;
                            let response =
                                kit::segmented_tab(ui, palette, tab_width, label, count, active);
                            if response.clicked() {
                                state.tab = tab;
                                state.editing_entry = None;
                            }
                        }
                    });
                });
            ui.add_space(7.0);

            let content_height = (ui.available_height() - 54.0).max(40.0);
            let (_, viewport) = ui.allocate_space(egui::vec2(width, content_height));
            let mut body = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("server_form_body")
                    .max_rect(viewport)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            body.set_clip_rect(ui.clip_rect().intersect(viewport));
            egui::ScrollArea::vertical()
                .id_salt(("server_form", state.tab))
                .auto_shrink([false, false])
                .max_width(width)
                .max_height(content_height)
                .show(&mut body, |ui| match state.tab {
                    ServerFormTab::General => render_server_general(ui, state, palette),
                    ServerFormTab::Launch => {
                        kit::card(ui, palette, crate::lucide::PLAY, "Launch options", |ui| {
                            kit::switch(
                                ui,
                                &mut state.own_console,
                                "Use an external terminal",
                                Some("Run the command in its own terminal window."),
                                palette,
                            );
                            ui.add_space(8.0);
                            kit::switch(
                                ui,
                                &mut state.auto_restart,
                                "Restart after a crash",
                                Some("Start the server again if it exits unexpectedly."),
                                palette,
                            );
                            ui.add_space(8.0);
                            kit::switch(
                                ui,
                                &mut state.autostart,
                                "Start when Server Launcher opens",
                                Some("Start this server automatically when the app launches."),
                                palette,
                            );
                        })
                    }
                    ServerFormTab::Advanced => render_server_advanced(ui, state, palette),
                    ServerFormTab::Actions | ServerFormTab::Links => {
                        let actions = state.tab == ServerFormTab::Actions;
                        let entries = if actions {
                            &mut state.actions
                        } else {
                            &mut state.links
                        };
                        render_server_entries(
                            ui,
                            entries,
                            &mut state.editing_entry,
                            actions,
                            palette,
                        );
                    }
                });

            ui.add_space(5.0);
            if let Some(error) = &state.error_msg {
                ui.add_sized(
                    [width, 13.0],
                    egui::Label::new(RichText::new(error).size(11.0).color(palette.danger))
                        .truncate()
                        .halign(egui::Align::Min),
                )
                .on_hover_text(error);
            } else {
                ui.allocate_space(egui::vec2(width, 13.0));
            }
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if state.is_edit {
                        "Save changes"
                    } else {
                        "Add server"
                    };
                    let save = ui.add(
                        egui::Button::new(
                            RichText::new(label)
                                .size(12.0)
                                .strong()
                                .color(palette.accent_text),
                        )
                        .fill(palette.accent)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(95.0, 29.0)),
                    );
                    kit::focus_ring(ui, palette, &save, save.rect, 8.0);
                    if save.clicked() {
                        match state.to_server_config() {
                            Ok(config) => {
                                let old_key = state.is_edit.then(|| state.original_key.clone());
                                action = ModalAction::SaveServer(config, old_key);
                                state.open = false;
                            }
                            Err(error) => state.error_msg = Some(error),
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
    action
}

fn render_server_general(ui: &mut egui::Ui, state: &mut AddEditModalState, palette: &ThemePalette) {
    if !state.is_edit {
        kit::card_frame(palette)
            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
            .show(ui, |ui| {
                let compact = ui.available_width() < 300.0;
                let labels = |ui: &mut egui::Ui| {
                    ui.label(RichText::new("Template").size(11.0).strong());
                    ui.label(
                        RichText::new("Optional")
                            .size(11.0)
                            .color(palette.text_muted),
                    );
                };
                if compact {
                    ui.horizontal(labels);
                }
                ui.horizontal(|ui| {
                    if !compact {
                        labels(ui);
                    }
                    render_server_template_controls(ui, state, palette);
                });
            });
        ui.add_space(7.0);
    }

    kit::card(ui, palette, crate::lucide::SERVER, "Server details", |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        kit::two_fields(
            ui,
            |ui| {
                kit::field_label(ui, "Server name", true, palette);
                kit::text_field(ui, &mut state.name, "e.g. Frontend app", false, palette);
            },
            |ui| {
                kit::field_label(ui, "Group", false, palette);
                kit::text_field(ui, &mut state.group, "General", false, palette);
            },
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Quick groups")
                    .size(11.0)
                    .color(palette.text_muted),
            );
            for preset in ["Frontend", "Backend", "DB", "General"] {
                let active = state.group == preset;
                let button = egui::Button::new(RichText::new(preset).size(11.0).color(if active {
                    palette.info
                } else {
                    palette.text_secondary
                }))
                .fill(if active {
                    palette.info_subtle
                } else {
                    palette.bg_button
                })
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(999.0));
                if ui.add(button).clicked() {
                    state.group = preset.to_owned();
                }
            }
        });

        ui.add_space(4.0);
        kit::field_label(ui, "Working directory", true, palette);
        ui.horizontal(|ui| {
            let input_width = (ui.available_width() - 84.0 - ui.spacing().item_spacing.x).max(80.0);
            ui.allocate_ui_with_layout(
                egui::vec2(input_width, 29.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(input_width);
                    let hint = if cfg!(windows) {
                        r"C:\Projects\my-app"
                    } else {
                        "/home/you/my-app"
                    };
                    server_code_field(ui, &mut state.cwd, hint, palette);
                },
            );
            if kit::secondary_button(ui, format!("{} Browse", crate::lucide::FOLDER), palette)
                .clicked()
            {
                if let Some(folder) = crate::file_picker::FileDialog::new().pick_folder() {
                    state.cwd = folder.to_string_lossy().into_owned();
                }
            }
        });
        kit::hint(
            ui,
            palette,
            "Folder where the command runs. Use . for the current directory.",
        );

        ui.add_space(4.0);
        ui.horizontal_top(|ui| {
            let port_width = (ui.available_width() * 0.24).max(80.0);
            let command_width =
                (ui.available_width() - port_width - ui.spacing().item_spacing.x).max(80.0);
            ui.allocate_ui_with_layout(
                egui::vec2(command_width, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(command_width);
                    kit::field_label(ui, "Start command", true, palette);
                    server_code_field(ui, &mut state.command, "npm run dev", palette);
                },
            );
            ui.vertical(|ui| {
                ui.set_width(port_width);
                kit::field_label(ui, "Port", false, palette);
                kit::text_field(ui, &mut state.port_str, "0", false, palette);
            });
        });
        kit::hint(ui, palette, "Port is optional · 0 disables port monitoring");
    });
}
