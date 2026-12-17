pub(crate) const DIALOG_MARGIN: f32 = 16.0;

pub(crate) fn dialog_frame(palette: &ThemePalette) -> Frame {
    Frame::none()
        .fill(palette.bg_main)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(14.0))
        .shadow(egui::epaint::Shadow {
            offset: egui::vec2(0.0, 4.0),
            blur: 16.0,
            spread: 0.0,
            color: Color32::from_black_alpha(120),
        })
        .inner_margin(egui::Margin::same(DIALOG_MARGIN))
}

pub(crate) fn apply_dialog_style(ui: &mut Ui, palette: &ThemePalette) {
    *ui.visuals_mut() = palette.egui_visuals();
    apply_text_styles(ui);
    ui.spacing_mut().item_spacing = egui::vec2(8.0, 5.0);
    ui.spacing_mut().interact_size.y = 29.0;
    ui.spacing_mut().button_padding = egui::vec2(9.0, 4.0);
    let widgets = &mut ui.visuals_mut().widgets;
    for widget in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active] {
        widget.bg_stroke = Stroke::NONE;
        widget.rounding = Rounding::same(CONTROL_RADIUS);
    }
}

/// Apply the dialog's compact base text sizes to a `Ui`.
pub(crate) fn apply_text_styles(ui: &mut Ui) {
    ui.style_mut()
        .text_styles
        .insert(TextStyle::Body, egui::FontId::proportional(11.0));
    ui.style_mut()
        .text_styles
        .insert(TextStyle::Button, egui::FontId::proportional(10.5));
    ui.style_mut()
        .text_styles
        .insert(TextStyle::Small, egui::FontId::proportional(10.0));
    ui.style_mut()
        .text_styles
        .insert(TextStyle::Monospace, egui::FontId::monospace(11.0));
}

pub(crate) fn segmented_track(palette: &ThemePalette) -> Frame {
    Frame::none()
        .fill(palette.bg_input)
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::same(4.0))
}

pub(crate) fn segmented_tab(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    width: f32,
    label: &str,
    count: usize,
    active: bool,
) -> egui::Response {
    let color = if active {
        palette.accent_text
    } else {
        palette.text_secondary
    };
    let response = ui.add_sized(
        [width, 28.0],
        egui::Button::new("")
            .fill(if active {
                palette.accent
            } else {
                Color32::TRANSPARENT
            })
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(8.0)),
    );
    let accessible_name = if count > 0 {
        format!("{label} ({count})")
    } else {
        label.to_owned()
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            active,
            &accessible_name,
        )
    });
    let painter = ui
        .painter()
        .with_clip_rect(ui.clip_rect().intersect(response.rect));
    let mut job = egui::text::LayoutJob::simple_singleline(
        label.to_owned(), egui::FontId::proportional(11.0), color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width((width - 8.0).max(0.0));
    let text = painter.layout_job(job);
    let count_text =
        painter.layout_no_wrap(count.to_string(), egui::FontId::proportional(10.0), color);
    let badge_width = (count_text.size().x + 8.0).max(15.0);
    let show_badge = count > 0 && text.size().x + badge_width + 9.0 <= width;
    let group_width = text.size().x + if show_badge { badge_width + 5.0 } else { 0.0 };
    let center = response.rect.center();
    let left = center.x - group_width / 2.0;
    let label_pos = egui::pos2(left, center.y - text.size().y / 2.0);
    let label_right = left + text.size().x;
    painter.galley(label_pos, text, color);
    if show_badge {
        let badge = egui::Rect::from_center_size(
            egui::pos2(label_right + 5.0 + badge_width / 2.0, center.y),
            egui::vec2(badge_width, 15.0),
        );
        let fill = if active {
            Color32::from_white_alpha(36)
        } else {
            palette.bg_button
        };
        painter.rect_filled(badge, 8.0, fill);
        painter.galley(badge.center() - count_text.size() / 2.0, count_text, color);
    }
    focus_ring(ui, palette, &response, response.rect, 9.0);
    response.on_hover_text(accessible_name)
}
