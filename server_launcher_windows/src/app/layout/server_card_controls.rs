fn render_server_card_title(
    ui: &mut Ui,
    name: &str,
    width: f32,
    height: f32,
    selected: bool,
    p: &crate::theme::ThemePalette,
) -> egui::Response {
    let row = ui
        .allocate_ui_with_layout(
            egui::vec2(width, height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_width(width);
                ui.add(
                    egui::Label::new(RichText::new(name).size(12.5).strong().color(if selected {
                        p.accent
                    } else {
                        p.text_primary
                    }))
                    .truncate()
                    .halign(egui::Align::Min),
                );
            },
        )
        .response;
    let response = ui.interact(row.rect, row.id.with("select_output"), egui::Sense::click());
    let hint = format!("Show output for {}", name);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), selected, &hint)
    });
    if response.has_focus() {
        ui.painter().rect_stroke(
            row.rect,
            Rounding::same(4.0),
            Stroke::new(1.0_f32, p.accent),
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .hover_tip(hint)
}

fn render_modern_toggle_switch(
    ui: &mut Ui,
    on: &mut bool,
    p: &crate::theme::ThemePalette,
    label: &str,
) -> bool {
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(30.0, 16.0), egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *on, label)
    });
    let how_on = ui.ctx().animate_bool(response.id, *on);
    let rounding = Rounding::same(8.0);
    let fill = if *on {
        p.accent
    } else if response.hovered() {
        p.bg_card_active
    } else {
        p.bg_button_hover
    };
    ui.painter().rect_filled(rect, rounding, fill);
    if response.has_focus() {
        ui.painter()
            .rect_stroke(rect.expand(2.0), rounding, Stroke::new(1.5_f32, p.accent));
    }
    let circle_x = egui::lerp((rect.left() + 8.0)..=(rect.right() - 8.0), how_on);
    let thumb = if *on { p.accent_text } else { p.text_muted };
    ui.painter()
        .circle_filled(egui::pos2(circle_x, rect.center().y), 5.0, thumb);
    let changed = response.changed();
    response.hover_tip(label);
    changed
}
