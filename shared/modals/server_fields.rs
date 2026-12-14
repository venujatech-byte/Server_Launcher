fn render_server_template_controls(
    ui: &mut egui::Ui,
    state: &mut AddEditModalState,
    palette: &ThemePalette,
) {
    let apply_size = egui::vec2(72.0, 29.0);
    let combo_width = (ui.available_width() - apply_size.x - ui.spacing().item_spacing.x).max(40.0);
    let selected = state
        .selected_template_idx
        .checked_sub(1)
        .and_then(|index| SERVER_TEMPLATES.get(index))
        .map_or("Custom server", |template| template.name);
    ui.allocate_ui_with_layout(
        egui::vec2(combo_width, apply_size.y),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            let widgets = &mut ui.visuals_mut().widgets;
            for visuals in [
                &mut widgets.inactive,
                &mut widgets.hovered,
                &mut widgets.active,
                &mut widgets.open,
            ] {
                visuals.weak_bg_fill = palette.bg_button;
                visuals.rounding = Rounding::same(9.0);
                visuals.bg_stroke = Stroke::NONE;
            }
            let dropdown = egui::ComboBox::from_id_salt("template_select")
                .selected_text(selected)
                .width(combo_width)
                .truncate()
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut state.selected_template_idx, 0, "Custom server");
                    for (index, template) in SERVER_TEMPLATES.iter().enumerate() {
                        ui.selectable_value(
                            &mut state.selected_template_idx,
                            index + 1,
                            template.name,
                        );
                    }
                });
            kit::focus_ring(ui, palette, &dropdown.response, dropdown.response.rect, 9.0);
        },
    );
    let enabled = state.selected_template_idx != 0;
    let apply = ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new("Apply").color(if enabled {
            palette.text_primary
        } else {
            palette.text_muted
        }))
        .fill(palette.bg_button)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(9.0))
        .min_size(apply_size)
        .wrap_mode(egui::TextWrapMode::Extend),
    );
    kit::focus_ring(ui, palette, &apply, apply.rect, 9.0);
    if apply.clicked() {
        state.apply_template(state.selected_template_idx);
    }
}

fn server_code_field(
    ui: &mut egui::Ui,
    value: &mut String,
    hint: &str,
    palette: &ThemePalette,
) -> egui::Response {
    ui.scope(|ui| {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        ui.style_mut().override_font_id = Some(font);
        kit::text_field(ui, value, hint, false, palette)
    })
    .inner
}

fn render_server_advanced(
    ui: &mut egui::Ui,
    state: &mut AddEditModalState,
    palette: &ThemePalette,
) {
    kit::card(
        ui,
        palette,
        crate::lucide::SLIDERS,
        "Advanced settings",
        |ui| {
            kit::field_label(ui, "Identifier (optional)", false, palette);
            ui.add_enabled_ui(!state.is_edit, |ui| {
                kit::text_field(
                    ui,
                    &mut state.key,
                    "Generated from the name if empty",
                    false,
                    palette,
                );
            })
            .response
            .on_hover_text("Existing server identifiers cannot be changed here.");
            ui.add_space(8.0);
            kit::field_label(ui, "Stop command (optional)", false, palette);
            server_code_field(
                ui,
                &mut state.stop_command,
                "Leave empty to stop the process directly",
                palette,
            );
            ui.add_space(8.0);
            kit::field_label(ui, "Environment variables", false, palette);
            egui::Frame::none()
                .fill(palette.bg_input)
                .rounding(Rounding::same(9.0))
                .inner_margin(egui::Margin::symmetric(12.0, 6.0))
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut state.env_text)
                            .frame(false)
                            .clip_text(true)
                            .font(egui::TextStyle::Monospace)
                            .hint_text(
                                RichText::new("KEY=VALUE\nOne variable per line")
                                    .color(palette.text_muted),
                            )
                            .desired_rows(5)
                            .desired_width(ui.available_width()),
                    );
                });
        },
    );
}

fn render_server_entries(
    ui: &mut egui::Ui,
    entries: &mut Vec<(String, String)>,
    editing: &mut Option<usize>,
    actions: bool,
    palette: &ThemePalette,
) {
    let (title, singular, icon, description, placeholder) = if actions {
        (
            "Actions",
            "action",
            crate::lucide::ZAP,
            "Commands run in this server's working directory.",
            "npm run build",
        )
    } else {
        (
            "Links",
            "link",
            crate::lucide::EXTERNAL_LINK,
            "Quick links shown on this server.",
            "http://localhost:3000",
        )
    };
    kit::card(
        ui,
        palette,
        icon,
        &format!("{title}  {}", entries.len()),
        |ui| {
            ui.label(
                RichText::new(description)
                    .size(11.0)
                    .color(palette.text_muted),
            );
            ui.add_space(6.0);
            let mut remove = None;
            for (index, (label, value)) in entries.iter_mut().enumerate() {
                ui.push_id(index, |ui| {
                    egui::Frame::none()
                        .fill(palette.bg_main)
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::same(9.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            if *editing == Some(index) {
                                kit::field_label(ui, "Label", false, palette);
                                kit::text_field(ui, label, "Label", false, palette);
                                kit::field_label(
                                    ui,
                                    if actions { "Command" } else { "URL" },
                                    false,
                                    palette,
                                );
                                server_code_field(ui, value, placeholder, palette);
                                if kit::secondary_button(ui, "Done", palette).clicked() {
                                    *editing = None;
                                }
                            } else {
                                ui.horizontal(|ui| {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::Vec2::splat(28.0),
                                        egui::Sense::hover(),
                                    );
                                    let (fill, color) = if actions {
                                        (palette.warning_subtle, palette.warning)
                                    } else {
                                        (palette.info_subtle, palette.info)
                                    };
                                    ui.painter().rect_filled(rect, 8.0, fill);
                                    ui.painter().text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        icon,
                                        egui::FontId::proportional(13.0),
                                        color,
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            for (glyph, caption, color) in [
                                                (crate::lucide::TRASH, "Remove", palette.danger),
                                                (crate::lucide::PENCIL, "Edit", palette.text_muted),
                                            ] {
                                                let tooltip = format!("{caption} {singular}");
                                                let button = ui.add_sized(
                                                    [23.0, 26.0],
                                                    egui::Button::new(
                                                        RichText::new(glyph)
                                                            .size(13.0)
                                                            .color(color),
                                                    )
                                                    .frame(false),
                                                );
                                                button.widget_info(|| {
                                                    egui::WidgetInfo::labeled(
                                                        egui::WidgetType::Button,
                                                        ui.is_enabled(),
                                                        &tooltip,
                                                    )
                                                });
                                                kit::focus_ring(
                                                    ui,
                                                    palette,
                                                    &button,
                                                    button.rect,
                                                    6.0,
                                                );
                                                if button.on_hover_text(tooltip).clicked() {
                                                    if caption == "Remove" {
                                                        remove = Some(index);
                                                    } else {
                                                        *editing = Some(index);
                                                    }
                                                }
                                            }
                                            ui.with_layout(
                                                egui::Layout::top_down(egui::Align::Min),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.y = 2.0;
                                                    let title = if label.is_empty() {
                                                        "Untitled"
                                                    } else {
                                                        label.as_str()
                                                    };
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(title)
                                                                .size(11.0)
                                                                .strong(),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(title);
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(value.as_str())
                                                                .monospace()
                                                                .color(palette.text_muted),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(value.as_str());
                                                },
                                            );
                                        },
                                    );
                                });
                            }
                        });
                });
            }
            if let Some(index) = remove {
                entries.remove(index);
                *editing = None;
            }
            if ui
                .add_sized(
                    [ui.available_width(), 32.0],
                    egui::Button::new(
                        RichText::new(format!("{} Add {singular}", crate::lucide::PLUS)).size(11.0),
                    )
                    .fill(palette.bg_button)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(9.0)),
                )
                .clicked()
            {
                *editing = Some(entries.len());
                entries.push((String::new(), String::new()));
            }
        },
    );
}
