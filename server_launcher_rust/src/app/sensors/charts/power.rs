fn draw_estimated_power_waveform(ui: &mut Ui, height: f32, watts: f32, accent: Color32) {
    let (response, painter) = ui.allocate_painter(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let rect = response.rect;
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.ctx().request_repaint_after(Duration::from_millis(100));

    painter.rect_filled(rect, Rounding::same(6.0), ui.visuals().extreme_bg_color);

    let y_bot = rect.bottom() - 12.0;
    let y_top = rect.top() + 12.0;
    let plot_h = y_bot - y_top;
    let left = rect.left() + 46.0;
    let right = rect.right() - 12.0;
    if right - left < 72.0 {
        return;
    }
    let intervals = if height >= 100.0 { 6 } else { 3 };
    let step_watts = ((watts * 1.35 / 6.0).ceil().max(1.0) * 6.0) / intervals as f32;
    let max_watts = step_watts * intervals as f32;

    for tick in 0..=intervals {
        let y = y_bot - tick as f32 / intervals as f32 * plot_h;
        painter.text(
            egui::pos2(left - 8.0, y),
            egui::Align2::RIGHT_CENTER,
            format!("{:.0} W", tick as f32 * step_watts),
            egui::FontId::proportional(10.0),
            ui.visuals().weak_text_color(),
        );
        draw_dotted_hline(
            &painter,
            y,
            left,
            right,
            Stroke::new(1.0_f32, ui.visuals().weak_text_color().gamma_multiply(0.35)),
            4.0,
            4.0,
        );
    }

    let n = 48;
    let step_x = (right - left) / (n - 1) as f32;
    let time_sec = ui.input(|i| i.time as f32);

    let to_y = |w: f32| -> f32 {
        let norm = (w / max_watts).clamp(0.0, 1.0);
        y_bot - norm * plot_h
    };

    let pts: Vec<egui::Pos2> = (0..n)
        .map(|i| {
            let x = left + i as f32 * step_x;
            let progress = i as f32 / (n - 1) as f32;
            // Animated smooth ripple
            let a = progress * std::f32::consts::TAU * 1.5 - time_sec * 1.8;
            let ripple = (a.sin() * 0.045 + (a * 2.3).cos() * 0.015) * watts;
            let current_w = (watts + (ripple - watts * 0.10) * (1.0 - progress)).max(0.0);
            egui::pos2(x, to_y(current_w))
        })
        .collect();

    // Gradient Mesh Fill under curve
    let mut mesh = egui::Mesh::default();
    let c_top = accent_with_alpha(accent, 92);
    let c_bot = accent_with_alpha(accent, 14);
    for i in 0..(pts.len() - 1) {
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let b1 = egui::pos2(p1.x, y_bot);
        let b2 = egui::pos2(p2.x, y_bot);
        let idx = mesh.vertices.len() as u32;
        mesh.vertices.push(egui::epaint::Vertex {
            pos: p1,
            uv: egui::epaint::WHITE_UV,
            color: c_top,
        });
        mesh.vertices.push(egui::epaint::Vertex {
            pos: p2,
            uv: egui::epaint::WHITE_UV,
            color: c_top,
        });
        mesh.vertices.push(egui::epaint::Vertex {
            pos: b2,
            uv: egui::epaint::WHITE_UV,
            color: c_bot,
        });
        mesh.vertices.push(egui::epaint::Vertex {
            pos: b1,
            uv: egui::epaint::WHITE_UV,
            color: c_bot,
        });
        mesh.indices
            .extend_from_slice(&[idx, idx + 1, idx + 2, idx, idx + 2, idx + 3]);
    }
    painter.add(egui::Shape::mesh(mesh));

    // Outer glow line segment
    for i in 0..(pts.len() - 1) {
        painter.line_segment([pts[i], pts[i + 1]], Stroke::new(2.4_f32, accent));
    }

    // Glowing telemetry head on the rightmost point
    if let Some(&last_pt) = pts.last() {
        painter.circle_filled(last_pt, 6.0, accent_with_alpha(accent, 80));
        painter.circle_filled(last_pt, 3.0, ui.visuals().text_color());

        // Floating readout chip
        let tag_w = 72.0_f32;
        let tag_h = 16.0_f32;
        let tag_rect = egui::Rect::from_min_size(
            egui::pos2(
                last_pt.x - tag_w - 6.0,
                (last_pt.y - tag_h - 4.0).max(rect.top() + 4.0),
            ),
            egui::vec2(tag_w, tag_h),
        );
        painter.rect_filled(
            tag_rect,
            Rounding::same(3.0),
            ui.visuals().widgets.noninteractive.bg_fill,
        );
        painter.rect_stroke(tag_rect, Rounding::same(3.0), Stroke::new(1.0_f32, accent));
        let label_str = format!("{:.1} W EST.", watts);
        painter.text(
            tag_rect.center(),
            egui::Align2::CENTER_CENTER,
            label_str,
            egui::FontId::monospace(8.5),
            ui.visuals().text_color(),
        );
    }
}
