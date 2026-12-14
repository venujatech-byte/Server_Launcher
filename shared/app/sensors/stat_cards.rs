fn render_big_stat_card(
    ui: &mut Ui,
    icon: &str,
    title: &str,
    hero_val: &str,
    hero_unit: &str,
    subtitle: &str,
    left_stat: &str,
    right_stat: &str,
    sparkline_data: &[f32],
    sparkline_max: f32,
    dotted_ratio: Option<f32>,
    accent_color: Color32,
    bg_card: Color32,
    text_muted: Color32,
) {
    Frame::none()
        .fill(bg_card)
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::symmetric(18.0, 15.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(icon).size(15.0).color(accent_color));
                ui.add(egui::Label::new(RichText::new(title).size(11.0).monospace().strong().color(text_muted)).truncate()).hover_tip(title);
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.add(egui::Label::new(RichText::new(hero_val).size(if hero_val.len() > 12 { 24.0 } else { 34.0 }).strong().color(ui.visuals().text_color())).truncate()).hover_tip(hero_val);
                if !hero_unit.is_empty() {
                    ui.add(egui::Label::new(RichText::new(hero_unit).size(12.0).color(text_muted)).truncate()).hover_tip(hero_unit);
                }
            });
            ui.add_space(2.0);
            ui.add(egui::Label::new(RichText::new(subtitle).size(11.0).monospace().color(text_muted)).truncate()).hover_tip(subtitle);
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                let width = ((ui.available_width() - ui.spacing().item_spacing.x) * 0.5).max(0.0);
                ui.add_sized(egui::vec2(width, 17.0), egui::Label::new(RichText::new(left_stat).size(10.0).monospace().color(text_muted)).truncate()).hover_tip(left_stat);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_sized(egui::vec2(width, 17.0), egui::Label::new(RichText::new(right_stat).size(10.0).monospace().color(text_muted)).truncate()).hover_tip(right_stat);
                });
            });
            ui.add_space(5.0);
            draw_card_sparkline(ui, 44.0, sparkline_data, sparkline_max, dotted_ratio, accent_color);
        });
}

fn draw_dual_network_chart(
    ui: &mut Ui,
    height: f32,
    tx_hist: &VecDeque<f32>,
    rx_hist: &VecDeque<f32>,
    peak_val: f32,
    accent: Color32,
) {
    let (response, painter) = ui.allocate_painter(egui::vec2(ui.available_width(), height), egui::Sense::hover());
    let rect = response.rect;

    painter.rect_filled(rect, Rounding::same(6.0), Color32::from_rgb(10, 14, 22));

    let y_base = rect.bottom() - 12.0;
    painter.line_segment(
        [egui::pos2(rect.left() + 10.0, y_base), egui::pos2(rect.right() - 10.0, y_base)],
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 8)),
    );

    let y_peak = rect.top() + rect.height() * 0.28;
    draw_dotted_hline(
        &painter,
        y_peak,
        rect.left() + 10.0,
        rect.right() - 10.0,
        Stroke::new(1.2_f32, accent_with_alpha(accent, 120)),
        6.0,
        4.0,
    );

    let n = tx_hist.len().max(rx_hist.len());
    if n < 2 {
        return;
    }

    let graph_w = (rect.width() - 20.0).max(20.0);
    let step_x = graph_w / (n - 1) as f32;
    let max_v = peak_val.max(1.0);

    let rx_pts: Vec<egui::Pos2> = rx_hist
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = rect.left() + 10.0 + i as f32 * step_x;
            let norm = (v / max_v).clamp(0.02, 0.92);
            let y = y_base - norm * (y_base - rect.top() - 10.0);
            egui::pos2(x, y)
        })
        .collect();

    for i in 0..(rx_pts.len() - 1) {
        painter.line_segment([rx_pts[i], rx_pts[i + 1]], Stroke::new(1.8_f32, Color32::from_rgb(148, 163, 184)));
    }

    let tx_pts: Vec<egui::Pos2> = tx_hist
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = rect.left() + 10.0 + i as f32 * step_x;
            let norm = (v / max_v).clamp(0.02, 0.92);
            let y = y_base - norm * (y_base - rect.top() - 10.0);
            egui::pos2(x, y)
        })
        .collect();

    let mut mesh = egui::Mesh::default();
    let c_top = accent_with_alpha(accent, 30);
    let c_bot = accent_with_alpha(accent, 2);
    for i in 0..(tx_pts.len() - 1) {
        let p1 = tx_pts[i];
        let p2 = tx_pts[i + 1];
        let b1 = egui::pos2(p1.x, y_base);
        let b2 = egui::pos2(p2.x, y_base);
        let idx = mesh.vertices.len() as u32;
        mesh.vertices.push(egui::epaint::Vertex { pos: p1, uv: egui::epaint::WHITE_UV, color: c_top });
        mesh.vertices.push(egui::epaint::Vertex { pos: p2, uv: egui::epaint::WHITE_UV, color: c_top });
        mesh.vertices.push(egui::epaint::Vertex { pos: b2, uv: egui::epaint::WHITE_UV, color: c_bot });
        mesh.vertices.push(egui::epaint::Vertex { pos: b1, uv: egui::epaint::WHITE_UV, color: c_bot });
        mesh.indices.extend_from_slice(&[idx, idx + 1, idx + 2, idx, idx + 2, idx + 3]);
    }
    painter.add(egui::Shape::mesh(mesh));

    for i in 0..(tx_pts.len() - 1) {
        painter.line_segment([tx_pts[i], tx_pts[i + 1]], Stroke::new(2.0_f32, accent));
    }
}
