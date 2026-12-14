/// Status of a connection test. `None` leaves the status slot empty.
pub(crate) enum TestStatus<'a> {
    None,
    Untested,
    Checking,
    Unavailable(&'a str),
    Success(String),
    Failure { text: String, tooltip: String },
}

/// Secondary test button plus an optional one-line monospace status.
pub(crate) fn test_status(
    ui: &mut Ui,
    palette: &ThemePalette,
    button_text: WidgetText,
    enabled: bool,
    status: TestStatus<'_>,
    on_test: impl FnOnce(),
) {
    let enabled = enabled && ui.is_enabled();
    ui.horizontal_wrapped(|ui| {
        let response = ui.add_enabled(
            enabled,
            egui::Button::new(button_text.color(if enabled {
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
            .min_size(Vec2::new(140.0, 29.0)),
        );
        if response.clicked() {
            on_test();
        }
        focus_ring(ui, palette, &response, response.rect, CONTROL_RADIUS);
        let (dot_color, text, text_color, tooltip) = match status {
            TestStatus::None => return,
            TestStatus::Checking => (
                palette.warning,
                "Testing…".to_owned(),
                palette.text_muted,
                None,
            ),
            TestStatus::Untested => (
                palette.success,
                "Ready to register".to_owned(),
                palette.text_muted,
                None,
            ),
            TestStatus::Unavailable(reason) => {
                (palette.warning, reason.to_owned(), palette.warning, None)
            }
            TestStatus::Success(message) => (
                palette.success,
                message.clone(),
                palette.success,
                Some(message),
            ),
            TestStatus::Failure { text, tooltip } => {
                (palette.danger, text, palette.danger, Some(tooltip))
            }
        };
        ui.label(RichText::new("●").size(9.0).color(dot_color));
        let response =
            ui.add(Label::new(RichText::new(text).size(11.0).monospace().color(text_color)).wrap());
        if let Some(tip) = tooltip {
            response.on_hover_text(tip);
        }
    });
}
