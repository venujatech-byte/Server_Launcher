/// Card surface: 14px radius, 16px inner padding, fill only.
pub(crate) fn card_frame(palette: &ThemePalette) -> Frame {
    Frame::none()
        .fill(palette.bg_card)
        .rounding(Rounding::same(CARD_RADIUS))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::same(16.0))
}

/// 26px accent icon chip followed by a compact semibold title at `title_size`.
fn card_header(
    ui: &mut Ui,
    icon: &str,
    title: &str,
    title_size: f32,
    chevron: Option<bool>,
    palette: &ThemePalette,
) {
    ui.horizontal(|ui| {
        let (chip_rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
        ui.painter().rect_filled(
            chip_rect,
            Rounding::same(7.0),
            Color32::from_rgba_unmultiplied(
                palette.accent.r(),
                palette.accent.g(),
                palette.accent.b(),
                38,
            ),
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(chip_rect), |ui| {
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new(icon)
                        .size(12.0)
                        .color(palette.accent)
                        .strong(),
                );
            });
        });

        ui.add_space(8.0);
        ui.label(
            RichText::new(title)
                .size(title_size)
                .strong()
                .color(palette.text_primary),
        );

        if let Some(is_open) = chevron {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(if is_open {
                        crate::lucide::CHEVRON_DOWN
                    } else {
                        crate::lucide::CHEVRON_RIGHT
                    })
                    .size(12.0)
                    .color(palette.text_muted),
                );
            });
        }
    });
}

/// Standard card with a header and 10px gap before its contents.
pub(crate) fn card<R>(
    ui: &mut Ui,
    palette: &ThemePalette,
    icon: &str,
    title: &str,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let width = ui.available_width();
    card_frame(palette)
        .show(ui, |ui| {
            ui.set_width(width - 32.0);
            card_header(ui, icon, title, 11.0, None, palette);
            ui.add_space(10.0);
            contents(ui)
        })
        .inner
}

/// Compact borderless strip used for service actions and auto-detection.
pub(crate) fn strip_card<R>(
    ui: &mut Ui,
    palette: &ThemePalette,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let width = ui.available_width();
    Frame::none()
        .fill(palette.bg_card)
        .rounding(Rounding::same(CARD_RADIUS))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::symmetric(12.0, 12.0))
        .show(ui, |ui| {
            ui.set_width(width - 24.0);
            contents(ui)
        })
        .inner
}

/// Collapsible card. `open` is toggled by clicking the header.
pub(crate) fn collapsible_card<R>(
    ui: &mut Ui,
    palette: &ThemePalette,
    icon: &str,
    title: &str,
    open: &mut bool,
    contents: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let mut result = None;
    let width = ui.available_width();
    card_frame(palette).show(ui, |ui| {
        ui.set_width(width - 32.0);
        let width = ui.available_width();
        let (header_rect, header_response) =
            ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click());
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(header_rect), |ui| {
            // Non-obvious: collapsible headers were Button-styled before the
            // restyle, so keep them at 11.5 rather than the card-title 12.
            card_header(ui, icon, title, 11.0, Some(*open), palette);
        });
        let toggled = header_response.clicked()
            || (header_response.has_focus() && ui.input(|input| input.key_pressed(Key::Enter)));
        if toggled {
            *open = !*open;
            ui.ctx().request_repaint();
        }
        focus_ring(ui, palette, &header_response, header_rect, 8.0);
        if *open {
            ui.add_space(12.0);
            result = Some(contents(ui));
        }
    });
    result
}
