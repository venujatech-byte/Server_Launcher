/// Paint a 6px fading overlay scrollbar for a hidden egui scroll area.
pub(crate) fn paint_overlay_scrollbar(
    ui: &Ui,
    palette: &ThemePalette,
    output: &egui::containers::scroll_area::ScrollAreaOutput<()>,
) {
    let viewport = output.inner_rect;
    let content_height = output.content_size.y;
    let view_height = viewport.height();
    if content_height <= view_height + 1.0 || view_height <= 0.0 {
        return;
    }
    for step in 0..10 {
        let alpha = (150.0 * (1.0 - step as f32 / 10.0)) as u8;
        let top = Rect::from_min_max(
            egui::pos2(viewport.left(), viewport.top() + step as f32),
            egui::pos2(viewport.right(), viewport.top() + step as f32 + 1.0),
        );
        let bottom = Rect::from_min_max(
            egui::pos2(viewport.left(), viewport.bottom() - step as f32 - 1.0),
            egui::pos2(viewport.right(), viewport.bottom() - step as f32),
        );
        let fade = Color32::from_rgba_unmultiplied(
            palette.bg_main.r(),
            palette.bg_main.g(),
            palette.bg_main.b(),
            alpha,
        );
        ui.painter().rect_filled(top, 0.0, fade);
        ui.painter().rect_filled(bottom, 0.0, fade);
    }

    let track = Rect::from_min_max(
        egui::pos2(viewport.right() - 10.0, viewport.top()),
        egui::pos2(viewport.right() - 4.0, viewport.bottom()),
    );
    let max_offset = (content_height - view_height).max(1.0);
    let thumb_height =
        ((view_height / content_height) * view_height).clamp(28.0, view_height.max(28.0));
    let progress = (output.state.offset.y / max_offset).clamp(0.0, 1.0);
    let thumb = Rect::from_min_size(
        egui::pos2(
            track.left(),
            viewport.top() + progress * (view_height - thumb_height),
        ),
        Vec2::new(6.0, thumb_height),
    );

    let pointer_over_track = ui.input(|input| {
        input
            .pointer
            .latest_pos()
            .is_some_and(|position| track.contains(position))
    });
    let fade = ui
        .ctx()
        .animate_bool_responsive(output.id, pointer_over_track);
    let color = if pointer_over_track {
        palette.text_secondary
    } else {
        palette.bg_button_hover
    };
    let alpha = 0.15 + 0.85 * fade;
    ui.painter().rect_filled(
        thumb,
        Rounding::same(3.0),
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), (255.0 * alpha) as u8),
    );
}
