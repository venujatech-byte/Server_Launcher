fn draw_ram_waveform(
    ui: &mut Ui,
    height: f32,
    history: &VecDeque<(f32, f32)>,
    total_str: &str,
    accent: Color32,
) {
    let (response, painter) = ui.allocate_painter(egui::vec2(ui.available_width(), height), egui::Sense::hover());
    let rect = response.rect;

    painter.rect_filled(rect, Rounding::same(6.0), Color32::from_rgb(10, 15, 29));

    // Grid line at top
    let top_y = rect.top() + 18.0;
    painter.line_segment(
        [egui::pos2(rect.left() + 8.0, top_y), egui::pos2(rect.right() - 8.0, top_y)],
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 8)),
    );
    painter.text(
        egui::pos2(rect.left() + 12.0, rect.top() + 10.0),
        egui::Align2::LEFT_CENTER,
        format!("{} (100%)", total_str),
        egui::FontId::monospace(8.5),
        Color32::from_rgb(100, 116, 139),
    );

    if history.len() < 2 {
        return;
    }

    let n = history.len();
    let graph_w = (rect.width() - 16.0).max(20.0);
    let step_x = graph_w / (n - 1) as f32;

    let point = |i: usize, pct: f32| {
        let x = rect.left() + 8.0 + i as f32 * step_x;
        let norm = (pct / 100.0).clamp(0.04, 0.96);
        egui::pos2(x, rect.bottom() - 18.0 - norm * (rect.height() - 36.0))
    };

    // Missing swap samples are NaN. Leave a gap without changing the dash phase.
    let swap_stroke = Stroke::new(1.4_f32, Color32::from_rgb(96, 165, 250));
    for i in (0..n - 1).step_by(2) {
        let (start, end) = (history[i].1, history[i + 1].1);
        if start.is_finite() && end.is_finite() {
            painter.line_segment([point(i, start), point(i + 1, end)], swap_stroke);
        }
    }

    let ram_pts: Vec<_> = history.iter().enumerate().map(|(i, &(ram, _))| point(i, ram)).collect();
    let top_fill = accent_with_alpha(accent, 55);
    let bot_fill = accent_with_alpha(accent, 3);
    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(4 * (n - 1));
    mesh.indices.reserve(6 * (n - 1));
    for i in 0..(ram_pts.len() - 1) {
        let p1 = ram_pts[i];
        let p2 = ram_pts[i + 1];
        let b1 = egui::pos2(p1.x, rect.bottom() - 6.0);
        let b2 = egui::pos2(p2.x, rect.bottom() - 6.0);

        let idx = mesh.vertices.len() as u32;
        mesh.vertices.push(egui::epaint::Vertex { pos: p1, uv: egui::epaint::WHITE_UV, color: top_fill });
        mesh.vertices.push(egui::epaint::Vertex { pos: p2, uv: egui::epaint::WHITE_UV, color: top_fill });
        mesh.vertices.push(egui::epaint::Vertex { pos: b2, uv: egui::epaint::WHITE_UV, color: bot_fill });
        mesh.vertices.push(egui::epaint::Vertex { pos: b1, uv: egui::epaint::WHITE_UV, color: bot_fill });

        mesh.indices.extend_from_slice(&[idx, idx + 1, idx + 2, idx, idx + 2, idx + 3]);
    }
    painter.add(egui::Shape::mesh(mesh));

    for i in 0..(ram_pts.len() - 1) {
        painter.line_segment([ram_pts[i], ram_pts[i + 1]], Stroke::new(2.0_f32, accent));
    }

    if let Some(&last_pt) = ram_pts.last() {
        painter.circle_filled(last_pt, 5.0, accent_with_alpha(accent, 90));
        painter.circle_filled(last_pt, 2.8, accent);
    }
}

#[test]
fn ram_chart_leaves_gaps_for_missing_swap_without_breaking_memory_trace() {
    let history = [f32::NAN, 8.0, 15.0, 25.0, 20.0, f32::NAN]
        .into_iter().map(|swap| (50.0, swap)).collect();
    let output = egui::Context::default().run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            draw_ram_waveform(ui, 120.0, &history, "8 GB", Color32::GREEN);
        });
    });
    let (mut dashes, mut memory) = (0, 0);
    for item in output.shapes {
        if let egui::Shape::LineSegment { points, stroke } = item.shape {
            assert!(points.iter().all(|p| p.is_finite()));
            if stroke.width == 1.4 { dashes += 1; }
            if stroke == Stroke::new(2.0_f32, Color32::GREEN).into() { memory += 1; }
        }
    }
    assert_eq!((dashes, memory), (1, 5));
}
