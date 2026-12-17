/// Static section heading with a padded body.
pub(crate) fn section<R>(
    ui: &mut Ui,
    palette: &ThemePalette,
    label: &str,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 35.0), Sense::hover());
    let enabled = ui.is_enabled();
    let fill = if enabled {
        palette.bg_main
    } else {
        palette.bg_subtle
    };
    ui.painter()
        .rect_filled(rect, Rounding::same(CONTROL_RADIUS), fill);
    ui.allocate_new_ui(
        egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(12.0, 0.0))),
        |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).size(11.5).strong().color(if enabled {
                    palette.text_primary
                } else {
                    palette.text_muted
                }));
            });
        },
    );
    ui.add_space(8.0);
    Frame::none()
        .fill(fill)
        .rounding(Rounding::same(CONTROL_RADIUS))
        .inner_margin(egui::Margin::same(10.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui)
        })
        .inner
}

/// Two equal columns when the card has at least 440px of content width.
pub(crate) fn two_fields<A, B>(
    ui: &mut Ui,
    first: impl FnOnce(&mut Ui) -> A,
    second: impl FnOnce(&mut Ui) -> B,
) -> (A, B) {
    let width = ui.available_width();
    if width + 32.0 < 440.0 {
        let a = first(ui);
        ui.add_space(12.0);
        let b = second(ui);
        return (a, b);
    }

    let gap = 14.0;
    let column = (width - gap) / 2.0;
    let mut a_result = None;
    let mut b_result = None;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_ui_with_layout(
            Vec2::new(column, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(column);
                a_result = Some(first(ui));
            },
        );
        let (gap_rect, _) = ui.allocate_exact_size(Vec2::new(gap, 1.0), Sense::hover());
        let _ = gap_rect;
        ui.allocate_ui_with_layout(
            Vec2::new(column, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(column);
                b_result = Some(second(ui));
            },
        );
    });
    (
        a_result.expect("first column closure ran"),
        b_result.expect("second column closure ran"),
    )
}
