fn button(
    ui: &mut Ui,
    palette: &ThemePalette,
    text: impl Into<WidgetText>,
    fill: Color32,
    text_color: Color32,
) -> Response {
    let enabled = ui.is_enabled();
    ui.add_enabled(
        enabled,
        egui::Button::new(text.into().color(if enabled {
            text_color
        } else {
            palette.text_muted
        }))
        .fill(if enabled { fill } else { palette.bg_subtle })
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(CONTROL_RADIUS))
        .min_size(Vec2::new(72.0, 29.0)),
    )
}

pub(crate) fn secondary_button(
    ui: &mut Ui,
    text: impl Into<WidgetText>,
    palette: &ThemePalette,
) -> Response {
    button(ui, palette, text, palette.bg_button, palette.text_primary)
}

pub(crate) fn destructive_button(
    ui: &mut Ui,
    text: impl Into<WidgetText>,
    palette: &ThemePalette,
) -> Response {
    button(ui, palette, text, palette.danger_subtle, palette.danger)
}

pub(crate) fn compact_button_widget_enabled(
    palette: &ThemePalette,
    text: impl Into<WidgetText>,
    enabled: bool,
) -> egui::Button<'static> {
    egui::Button::new(text.into().color(if enabled {
        palette.text_primary
    } else {
        palette.text_muted
    }))
    .fill(if enabled {
        palette.bg_button
    } else {
        palette.bg_subtle
    })
    .stroke(Stroke::NONE)
    .rounding(Rounding::same(CONTROL_RADIUS))
    .min_size(Vec2::new(88.0, 29.0))
}

pub(crate) fn compact_button(
    ui: &mut Ui,
    text: impl Into<WidgetText>,
    palette: &ThemePalette,
) -> Response {
    let enabled = ui.is_enabled();
    ui.add_enabled(
        enabled,
        compact_button_widget_enabled(palette, text, enabled),
    )
}
