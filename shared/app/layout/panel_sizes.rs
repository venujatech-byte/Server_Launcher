// Sidebar frames inherit the horizontal split layout; give their content a vertical, clipped body.
fn workspace_sidebar_body(ui: &mut Ui, reserve_header: bool) -> Ui {
    let mut rect = ui.max_rect();
    if reserve_header {
        rect.min.y = (rect.top() + WORKSPACE_HEADER_HEIGHT).min(rect.bottom());
    }
    let mut body = ui.new_child(egui::UiBuilder::new()
        .id_salt("workspace_sidebar_body")
        .max_rect(rect)
        .layout(egui::Layout::top_down(egui::Align::Min)));
    body.set_clip_rect(ui.clip_rect().intersect(rect));
    body
}

fn sensor_grid_columns(available: f32, gap: f32, count: usize) -> usize {
    if count == 0 { return 0; }
    let max_columns = (((available + gap) / (180.0 + gap)).floor() as usize).clamp(1, count);
    let rows = count.div_ceil(max_columns);
    count.div_ceil(rows)
}

// Keep cards readable and distribute a final short row instead of leaving a single card alone.
fn sensor_card_columns(ui: &mut Ui, count: usize, mut render: impl FnMut(&mut Ui, usize)) {
    let gap = ui.spacing().item_spacing.x;
    let available = ui.available_width();
    let columns = sensor_grid_columns(available, gap, count);
    if columns == 0 { return; }
    for start in (0..count).step_by(columns) {
        ui.horizontal_top(|ui| {
            let end = (start + columns).min(count);
            let cards = end - start;
            let width = ((available - gap * (cards - 1) as f32) / cards as f32).max(0.0);
            for index in start..end {
                ui.allocate_ui_with_layout(egui::vec2(width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(width);
                    ui.set_max_width(width);
                    render(ui, index);
                });
            }
        });
    }
}
