/// 11px label above a field. Required fields get a blue asterisk.
pub(crate) fn field_label(ui: &mut Ui, label: &str, required: bool, palette: &ThemePalette) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(label)
                    .size(11.0)
                    .color(palette.text_secondary),
            );
            if required {
                ui.label(RichText::new("*").size(11.0).strong().color(palette.accent));
            }
        });
    });
}

/// Muted hint using the default Small size, 6px below its field.
pub(crate) fn hint(ui: &mut Ui, palette: &ThemePalette, text: &str) {
    ui.add_space(5.0);
    ui.label(RichText::new(text).size(11.0).color(palette.text_muted));
}

/// Muted one-line status used in service strips and port suggestions.
pub(crate) fn status_line(ui: &mut Ui, palette: &ThemePalette, text: &str) {
    ui.label(RichText::new(text).small().color(palette.text_muted));
}

/// 33px single-line input with 12px horizontal padding.
pub(crate) fn text_field(
    ui: &mut Ui,
    text: &mut String,
    placeholder: &str,
    password: bool,
    palette: &ThemePalette,
) -> Response {
    text_field_with_disabled_style(
        ui,
        text,
        placeholder,
        password,
        palette,
        palette.bg_subtle,
        palette.text_muted,
    )
}

pub(crate) fn text_field_with_disabled_style(
    ui: &mut Ui,
    text: &mut String,
    placeholder: &str,
    password: bool,
    palette: &ThemePalette,
    disabled_fill: Color32,
    disabled_text: Color32,
) -> Response {
    let enabled = ui.is_enabled();
    let fill = if enabled {
        palette.bg_input
    } else {
        disabled_fill
    };
    let value_color = if enabled {
        palette.text_primary
    } else {
        disabled_text
    };
    let hint_color = palette.text_muted;
    let width = ui.available_width().max(80.0);
    let frame = Frame::none()
        .fill(fill)
        .rounding(Rounding::same(CONTROL_RADIUS))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::symmetric(12.0, 4.0));
    let field = frame.show(ui, |ui| {
        let mut edit = egui::TextEdit::singleline(text)
            .frame(false)
            .hint_text(RichText::new(placeholder).color(hint_color))
            .text_color(value_color)
            .desired_width((width - 24.0).max(20.0))
            .vertical_align(egui::Align::Center)
            .min_size(Vec2::new(0.0, 18.0));
        if password {
            edit = edit.password(true);
        }
        ui.add(edit)
    });

    field.inner
}

fn apply_control_visuals(ui: &mut Ui, fill: Color32, text_color: Color32) {
    ui.visuals_mut().widgets.inactive.bg_fill = fill;
    ui.visuals_mut().widgets.hovered.bg_fill = fill;
    ui.visuals_mut().widgets.active.bg_fill = fill;
    ui.visuals_mut().widgets.inactive.weak_bg_fill = fill;
    ui.visuals_mut().widgets.hovered.weak_bg_fill = fill;
    ui.visuals_mut().widgets.active.weak_bg_fill = fill;
    ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
    ui.visuals_mut().widgets.hovered.bg_stroke = Stroke::NONE;
    ui.visuals_mut().widgets.active.bg_stroke = Stroke::NONE;
    ui.visuals_mut().widgets.inactive.rounding = Rounding::same(CONTROL_RADIUS);
    ui.visuals_mut().widgets.hovered.rounding = Rounding::same(CONTROL_RADIUS);
    ui.visuals_mut().widgets.active.rounding = Rounding::same(CONTROL_RADIUS);
    ui.visuals_mut().widgets.inactive.fg_stroke = Stroke::new(1.0_f32, text_color);
    ui.visuals_mut().widgets.hovered.fg_stroke = Stroke::new(1.0_f32, text_color);
    ui.visuals_mut().widgets.active.fg_stroke = Stroke::new(1.0_f32, text_color);
}

/// Label + dropdown field with a #252833 surface.
pub(crate) fn select_field<T>(
    ui: &mut Ui,
    palette: &ThemePalette,
    label: &str,
    value: &mut T,
    items: &[(T, &str)],
    field_hint: Option<&str>,
) -> Response
where
    T: Clone + PartialEq,
{
    field_label(ui, label, false, palette);
    let selected = items
        .iter()
        .find(|(candidate, _)| candidate == &*value)
        .map_or("Custom", |(_, title)| *title);
    let response = ui
        .scope(|ui| {
            let enabled = ui.is_enabled();
            let fill = if enabled {
                palette.bg_button
            } else {
                palette.bg_subtle
            };
            let text_color = if enabled {
                palette.text_primary
            } else {
                palette.text_muted
            };
            apply_control_visuals(ui, fill, text_color);
            ui.spacing_mut().interact_size.y = FIELD_HEIGHT;
            let output = egui::ComboBox::from_id_salt(label)
                .selected_text(RichText::new(selected).color(text_color))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for (candidate, title) in items {
                        ui.selectable_value(value, candidate.clone(), *title);
                    }
                });
            output.response
        })
        .inner;
    focus_ring(ui, palette, &response, response.rect, CONTROL_RADIUS);
    if let Some(text) = field_hint {
        hint(ui, palette, text);
    }
    response
}

/// Numeric field used for ports and dimensions.
pub(crate) fn drag_field<T>(
    ui: &mut Ui,
    palette: &ThemePalette,
    label: &str,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
    prefix: &str,
    required: bool,
    suffix: Option<&str>,
) -> Response
where
    T: egui::emath::Numeric,
{
    field_label(ui, label, required, palette);
    let enabled = ui.is_enabled();
    let fill = if enabled {
        palette.bg_input
    } else {
        palette.bg_subtle
    };
    let text_color = if enabled {
        palette.text_primary
    } else {
        palette.text_muted
    };
    let response = ui
        .scope(|ui| {
            apply_control_visuals(ui, fill, text_color);
            let width = ui.available_width();
            let response = ui.add_sized(
                [width, FIELD_HEIGHT],
                egui::DragValue::new(value).range(range).prefix(prefix),
            );
            focus_ring(ui, palette, &response, response.rect, CONTROL_RADIUS);
            response
        })
        .inner;
    if let Some(text) = suffix {
        hint(ui, palette, text);
    }
    response
}

/// 32x18 switch with a 14px knob and a label to its right.
pub(crate) fn switch(
    ui: &mut Ui,
    on: &mut bool,
    label: &str,
    helper: Option<&str>,
    palette: &ThemePalette,
) -> Response {
    let track = Vec2::new(32.0, 18.0);
    let enabled = ui.is_enabled();
    let (track_fill, knob_fill) = if !enabled {
        (palette.bg_subtle, palette.text_muted)
    } else if *on {
        (palette.accent, palette.accent_text)
    } else {
        (palette.bg_button_hover, palette.text_secondary)
    };
    let knob_radius = 7.0;
    let label_color = if enabled {
        palette.text_secondary
    } else {
        palette.text_muted
    };
    let hint_color = palette.text_muted;
    let row_width = ui.available_width();
    let response = ui
        .allocate_ui_with_layout(
            Vec2::new(row_width, 29.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let (rect, mut switch_response) = ui.allocate_exact_size(track, Sense::click());
                if switch_response.clicked()
                    || (switch_response.has_focus()
                        && ui.input(|input| input.key_pressed(Key::Enter)))
                {
                    *on = !*on;
                    switch_response.mark_changed();
                    ui.ctx().request_repaint();
                }
                let track_fill = if enabled && switch_response.hovered() {
                    track_fill.gamma_multiply(0.88)
                } else {
                    track_fill
                };
                ui.painter()
                    .rect_filled(rect, Rounding::same(9.0), track_fill);
                let knob_x = if *on {
                    rect.max.x - 2.0 - knob_radius
                } else {
                    rect.min.x + 2.0 + knob_radius
                };
                ui.painter().circle_filled(
                    egui::pos2(knob_x, rect.center().y),
                    knob_radius,
                    knob_fill,
                );
                focus_ring(ui, palette, &switch_response, rect, 10.0);
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new(label).color(label_color)).wrap());
                switch_response
            },
        )
        .inner;
    if let Some(text) = helper {
        ui.horizontal_top(|ui| {
            ui.add_space(track.x + 8.0);
            ui.add(Label::new(RichText::new(text).size(11.0).color(hint_color)).wrap());
        });
    }
    response
}
