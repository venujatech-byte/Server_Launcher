fn render_custom_toggle_switch(ui: &mut Ui, on: &mut bool, accent: Color32) -> bool {
    let desired_size = egui::vec2(34.0, 18.0);
    let (rect, mut response) = ui.allocate_exact_size(desired_size, egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let how_on = if *on { 1.0_f32 } else { 0.0_f32 };
        let bg = if *on {
            accent
        } else {
            Color32::from_rgb(30, 41, 59)
        };
        ui.painter().rect_filled(rect, Rounding::same(9.0), bg);

        let circle_x = egui::lerp((rect.left() + 9.0)..=(rect.right() - 9.0), how_on);
        let center = egui::pos2(circle_x, rect.center().y);
        let thumb_color = if *on {
            Color32::from_rgb(10, 15, 29)
        } else {
            Color32::from_rgb(148, 163, 184)
        };
        ui.painter().circle_filled(center, 6.0, thumb_color);
    }
    response.changed()
}

#[derive(Clone)]
struct ServerTabDrag {
    key: String,
}

fn sync_server_tab_order(order: &mut Vec<String>, keys: &[String]) {
    let mut seen = HashSet::new();
    order.retain(|key| keys.contains(key) && seen.insert(key.clone()));
    for key in keys {
        if !order.contains(key) {
            order.push(key.clone());
        }
    }
}

fn move_server_tab(order: &mut Vec<String>, source: &str, target: &str, after: bool) -> bool {
    let Some(from) = order.iter().position(|key| key == source) else {
        return false;
    };
    let Some(to) = order.iter().position(|key| key == target) else {
        return false;
    };
    if from == to {
        return false;
    }
    let insertion = to + usize::from(after);
    let insertion = insertion - usize::from(from < insertion);
    if insertion == from {
        return false;
    }
    let key = order.remove(from);
    order.insert(insertion, key);
    true
}

fn notebook_tab_metrics(available: f32, count: usize) -> (f32, f32) {
    let count = count.max(1) as f32;
    let available = available.max(0.0);
    let gap = (available / count / 8.0).min(4.0);
    ((available - gap * (count - 1.0)) / count, gap)
}

fn render_notebook_tab(
    ui: &mut Ui,
    mut label: egui::text::LayoutJob,
    width: f32,
    active: bool,
    p: &crate::theme::ThemePalette,
) -> egui::Response {
    // Exact geometry prevents text padding or ellipses from pushing narrow tabs out of the row.
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, 28.0), egui::Sense::click_and_drag());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            active,
            &label.text,
        )
    });
    let fill = if response.is_pointer_button_down_on() {
        p.accent_subtle
    } else if response.hovered() {
        p.bg_button_hover
    } else if active { p.accent } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, Rounding::same(8.0), fill);
    let padding = (width / 8.0).min(10.0);
    label.wrap = egui::text::TextWrapping::truncate_at_width((width - padding * 2.0).max(0.0));
    let galley = ui.fonts(|fonts| fonts.layout_job(label));
    let pos = egui::pos2(
        rect.center().x - galley.size().x / 2.0,
        rect.center().y - galley.size().y / 2.0,
    );
    ui.painter()
        .with_clip_rect(rect.intersect(ui.clip_rect()))
        .galley(pos, galley, p.text_primary);
    if response.has_focus() {
        ui.painter()
            .rect_stroke(rect, Rounding::same(8.0), Stroke::new(1.0_f32, p.accent));
    }
    response
}
