fn draw_ram_waveform(
    ui: &mut Ui,
    height: f32,
    history: &VecDeque<(f32, f32)>,
    total_str: &str,
    accent: Color32,
) {
    let (response, painter) = ui.allocate_painter(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let rect = response.rect;

    painter.rect_filled(rect, Rounding::same(6.0), Color32::from_rgb(10, 15, 29));

    // Grid line at top
    let top_y = rect.top() + 18.0;
    painter.line_segment(
        [
            egui::pos2(rect.left() + 8.0, top_y),
            egui::pos2(rect.right() - 8.0, top_y),
        ],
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

    // 1. Cached Buffer / Standby dashed line (green)
    let cache_pts: Vec<egui::Pos2> = history
        .iter()
        .enumerate()
        .map(|(i, &(_, cache_pct))| {
            let x = rect.left() + 8.0 + i as f32 * step_x;
            let norm = (cache_pct / 100.0).clamp(0.04, 0.96);
            let y = rect.bottom() - 18.0 - norm * (rect.height() - 36.0);
            egui::pos2(x, y)
        })
        .collect();

    // Draw dashed line for cached
    for i in 0..(cache_pts.len() - 1) {
        if i % 2 == 0 {
            painter.line_segment(
                [cache_pts[i], cache_pts[i + 1]],
                Stroke::new(1.4_f32, Color32::from_rgb(96, 165, 250)),
            );
        }
    }

    // 2. Committed Active wave (cyan) with gradient fill
    let ram_pts: Vec<egui::Pos2> = history
        .iter()
        .enumerate()
        .map(|(i, &(ram_pct, _))| {
            let x = rect.left() + 8.0 + i as f32 * step_x;
            let norm = (ram_pct / 100.0).clamp(0.04, 0.96);
            let y = rect.bottom() - 18.0 - norm * (rect.height() - 36.0);
            egui::pos2(x, y)
        })
        .collect();

    let top_fill = accent_with_alpha(accent, 55);
    let bot_fill = accent_with_alpha(accent, 3);
    let mut mesh = egui::Mesh::default();
    for i in 0..(ram_pts.len() - 1) {
        let p1 = ram_pts[i];
        let p2 = ram_pts[i + 1];
        let b1 = egui::pos2(p1.x, rect.bottom() - 6.0);
        let b2 = egui::pos2(p2.x, rect.bottom() - 6.0);

        let idx = mesh.vertices.len() as u32;
        mesh.vertices.push(egui::epaint::Vertex {
            pos: p1,
            uv: egui::epaint::WHITE_UV,
            color: top_fill,
        });
        mesh.vertices.push(egui::epaint::Vertex {
            pos: p2,
            uv: egui::epaint::WHITE_UV,
            color: top_fill,
        });
        mesh.vertices.push(egui::epaint::Vertex {
            pos: b2,
            uv: egui::epaint::WHITE_UV,
            color: bot_fill,
        });
        mesh.vertices.push(egui::epaint::Vertex {
            pos: b1,
            uv: egui::epaint::WHITE_UV,
            color: bot_fill,
        });

        mesh.indices
            .extend_from_slice(&[idx, idx + 1, idx + 2, idx, idx + 2, idx + 3]);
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
