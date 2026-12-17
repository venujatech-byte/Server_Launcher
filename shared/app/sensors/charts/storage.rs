fn draw_disk_waveform(
    ui: &mut Ui,
    height: f32,
    write_hist: &VecDeque<f32>,
    read_hist: &VecDeque<f32>,
    accent: Color32,
) {
    let (response, painter) = ui.allocate_painter(egui::vec2(ui.available_width(), height), egui::Sense::hover());
    let rect = response.rect;

    painter.rect_filled(rect, Rounding::same(6.0), Color32::from_rgb(10, 15, 29));

    // Grid lines: 100 MB/s, 50 MB/s, 0 MB/s
    let levels = [(1.0_f32, "100 MB/s", ""), (0.5_f32, "50 MB/s", ""), (0.0_f32, "0 MB/s", "Now")];
    for (pct, left_label, right_label) in levels {
        let y = rect.bottom() - 18.0 - (rect.height() - 32.0) * pct;
        painter.line_segment(
            [egui::pos2(rect.left() + 50.0, y), egui::pos2(rect.right() - 40.0, y)],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 8)),
        );
        painter.text(
            egui::pos2(rect.left() + 10.0, y),
            egui::Align2::LEFT_CENTER,
            left_label,
            egui::FontId::monospace(8.5),
            Color32::from_rgb(100, 116, 139),
        );
        painter.text(
            egui::pos2(rect.right() - 10.0, y),
            egui::Align2::RIGHT_CENTER,
            right_label,
            egui::FontId::monospace(8.5),
            Color32::from_rgb(100, 116, 139),
        );
    }

    let n = write_hist.len().max(read_hist.len());
    if n < 2 {
        return;
    }

    let graph_w = (rect.width() - 95.0).max(20.0);
    let step_x = graph_w / (n - 1) as f32;
    let max_val = 100.0_f32;

    // Read curve (slate / white)
    let read_pts: Vec<egui::Pos2> = read_hist
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = rect.left() + 50.0 + i as f32 * step_x;
            let norm = (v / max_val).clamp(0.03, 0.97);
            let y = rect.bottom() - 18.0 - norm * (rect.height() - 32.0);
            egui::pos2(x, y)
        })
        .collect();

    let mut mesh_read = egui::Mesh::default();
    for i in 0..(read_pts.len() - 1) {
        let p1 = read_pts[i];
        let p2 = read_pts[i + 1];
        let b1 = egui::pos2(p1.x, rect.bottom() - 6.0);
        let b2 = egui::pos2(p2.x, rect.bottom() - 6.0);
        let idx = mesh_read.vertices.len() as u32;
        let c_top = Color32::from_rgba_unmultiplied(203, 213, 225, 25);
        let c_bot = Color32::from_rgba_unmultiplied(203, 213, 225, 2);
        mesh_read.vertices.push(egui::epaint::Vertex { pos: p1, uv: egui::epaint::WHITE_UV, color: c_top });
        mesh_read.vertices.push(egui::epaint::Vertex { pos: p2, uv: egui::epaint::WHITE_UV, color: c_top });
        mesh_read.vertices.push(egui::epaint::Vertex { pos: b2, uv: egui::epaint::WHITE_UV, color: c_bot });
        mesh_read.vertices.push(egui::epaint::Vertex { pos: b1, uv: egui::epaint::WHITE_UV, color: c_bot });
        mesh_read.indices.extend_from_slice(&[idx, idx + 1, idx + 2, idx, idx + 2, idx + 3]);
    }
    painter.add(egui::Shape::mesh(mesh_read));

    for i in 0..(read_pts.len() - 1) {
        painter.line_segment([read_pts[i], read_pts[i + 1]], Stroke::new(1.6_f32, Color32::from_rgb(203, 213, 225)));
    }

    // Write curve (cyan)
    let write_pts: Vec<egui::Pos2> = write_hist
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = rect.left() + 50.0 + i as f32 * step_x;
            let norm = (v / max_val).clamp(0.03, 0.97);
            let y = rect.bottom() - 18.0 - norm * (rect.height() - 32.0);
            egui::pos2(x, y)
        })
        .collect();

    let mut mesh_write = egui::Mesh::default();
    for i in 0..(write_pts.len() - 1) {
        let p1 = write_pts[i];
        let p2 = write_pts[i + 1];
        let b1 = egui::pos2(p1.x, rect.bottom() - 6.0);
        let b2 = egui::pos2(p2.x, rect.bottom() - 6.0);
        let idx = mesh_write.vertices.len() as u32;
        let c_top = accent_with_alpha(accent, 45);
        let c_bot = accent_with_alpha(accent, 3);
        mesh_write.vertices.push(egui::epaint::Vertex { pos: p1, uv: egui::epaint::WHITE_UV, color: c_top });
        mesh_write.vertices.push(egui::epaint::Vertex { pos: p2, uv: egui::epaint::WHITE_UV, color: c_top });
        mesh_write.vertices.push(egui::epaint::Vertex { pos: b2, uv: egui::epaint::WHITE_UV, color: c_bot });
        mesh_write.vertices.push(egui::epaint::Vertex { pos: b1, uv: egui::epaint::WHITE_UV, color: c_bot });
        mesh_write.indices.extend_from_slice(&[idx, idx + 1, idx + 2, idx, idx + 2, idx + 3]);
    }
    painter.add(egui::Shape::mesh(mesh_write));

    for i in 0..(write_pts.len() - 1) {
        painter.line_segment([write_pts[i], write_pts[i + 1]], Stroke::new(1.8_f32, accent));
    }

    if let Some(&last_pt) = write_pts.last() {
        painter.circle_filled(last_pt, 4.5, accent_with_alpha(accent, 80));
        painter.circle_filled(last_pt, 2.5, accent);
    }
}
