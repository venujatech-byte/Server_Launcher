#[inline]
fn accent_with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

fn draw_waveform(
    ui: &mut Ui,
    height: f32,
    values: &VecDeque<f32>,
    max_val: f32,
    stroke_color: Color32,
    fill_color: Color32,
) {
    let (response, painter) = ui.allocate_painter(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let rect = response.rect;

    // Dark canvas background
    painter.rect_filled(rect, Rounding::same(6.0), Color32::from_rgb(10, 15, 29));

    // Grid lines with labels at 100%, 75%, 50%, 25%, 0%
    let levels = [
        (1.00_f32, "100%"),
        (0.75_f32, "75%"),
        (0.50_f32, "50%"),
        (0.25_f32, "25%"),
        (0.00_f32, "0%"),
    ];
    for (pct, label) in levels {
        let y = rect.bottom() - 6.0 - (rect.height() - 12.0) * pct;
        painter.line_segment(
            [
                egui::pos2(rect.left() + 8.0, y),
                egui::pos2(rect.right() - 36.0, y),
            ],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 10)),
        );
        painter.text(
            egui::pos2(rect.right() - 8.0, y),
            egui::Align2::RIGHT_CENTER,
            label,
            egui::FontId::monospace(8.5),
            Color32::from_rgb(100, 116, 139),
        );
    }

    if values.len() < 2 {
        return;
    }

    let n = values.len();
    let graph_w = (rect.width() - 44.0).max(20.0);
    let step_x = graph_w / (n - 1) as f32;

    let points: Vec<egui::Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = rect.left() + 8.0 + i as f32 * step_x;
            let norm = (v / max_val).clamp(0.0, 1.0);
            let y = rect.bottom() - 6.0 - norm * (rect.height() - 14.0);
            egui::pos2(x, y)
        })
        .collect();

    let top_fill = fill_color;
    let bot_fill =
        Color32::from_rgba_unmultiplied(stroke_color.r(), stroke_color.g(), stroke_color.b(), 3);
    let mut mesh = egui::Mesh::default();
    for i in 0..(points.len() - 1) {
        let p1 = points[i];
        let p2 = points[i + 1];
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

    for i in 0..(points.len() - 1) {
        painter.line_segment(
            [points[i], points[i + 1]],
            Stroke::new(1.8_f32, stroke_color),
        );
    }

    if let Some(&last_pt) = points.last() {
        painter.circle_filled(last_pt, 5.0, stroke_color.gamma_multiply(0.4));
        painter.circle_filled(last_pt, 2.5, stroke_color);
    }
}

fn draw_core_waveform(ui: &mut Ui, width: f32, height: f32, values: &[f32], stroke_color: Color32) {
    let (response, painter) = ui.allocate_painter(egui::vec2(width, height), egui::Sense::hover());
    let rect = response.rect;

    if values.len() < 2 {
        return;
    }

    let n = values.len();
    let step_x = rect.width() / (n - 1) as f32;

    let points: Vec<Option<egui::Pos2>> = values
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            v.is_finite().then(|| {
                let x = rect.left() + i as f32 * step_x;
                let norm = (v / 100.0).clamp(0.03, 0.97);
                let y = rect.bottom() - 2.0 - norm * (rect.height() - 4.0);
                egui::pos2(x, y)
            })
        })
        .collect();

    let top_fill =
        Color32::from_rgba_unmultiplied(stroke_color.r(), stroke_color.g(), stroke_color.b(), 35);
    let bot_fill =
        Color32::from_rgba_unmultiplied(stroke_color.r(), stroke_color.g(), stroke_color.b(), 4);

    let mut mesh = egui::Mesh::default();
    for i in 0..(points.len() - 1) {
        let (Some(p1), Some(p2)) = (points[i], points[i + 1]) else {
            continue;
        };
        let b1 = egui::pos2(p1.x, rect.bottom());
        let b2 = egui::pos2(p2.x, rect.bottom());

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

    for i in 0..(points.len() - 1) {
        if let (Some(p1), Some(p2)) = (points[i], points[i + 1]) {
            painter.line_segment([p1, p2], Stroke::new(1.6_f32, stroke_color));
        }
    }

    if let Some(last_pt) = points.iter().rev().find_map(|point| *point) {
        painter.circle_filled(last_pt, 3.5, stroke_color.gamma_multiply(0.4));
        painter.circle_filled(last_pt, 2.0, stroke_color);
    }
}

#[allow(dead_code)]
fn draw_sparkline(ui: &mut Ui, width: f32, height: f32, usage: f32, stroke_color: Color32) {
    let (response, painter) = ui.allocate_painter(egui::vec2(width, height), egui::Sense::hover());
    let rect = response.rect;
    painter.rect_filled(rect, Rounding::same(4.0), Color32::from_rgb(10, 15, 29));
    let norm = (usage / 100.0).clamp(0.0, 1.0);
    let bar_w = rect.width() * norm;
    if bar_w > 0.0 {
        let fill_rect = egui::Rect::from_min_size(rect.min, egui::vec2(bar_w, rect.height()));
        painter.rect_filled(
            fill_rect,
            Rounding::same(4.0),
            stroke_color.gamma_multiply(0.2),
        );
    }
    let p1 = egui::pos2(rect.left(), rect.bottom() - 2.0);
    let p2 = egui::pos2(
        rect.left() + rect.width() * 0.35,
        rect.bottom() - (rect.height() * norm * 0.5) - 2.0,
    );
    let p3 = egui::pos2(
        rect.left() + rect.width() * 0.7,
        rect.bottom() - (rect.height() * norm * 0.8) - 2.0,
    );
    let p4 = egui::pos2(rect.right(), rect.bottom() - (rect.height() * norm) - 2.0);
    painter.line_segment([p1, p2], Stroke::new(1.5_f32, stroke_color));
    painter.line_segment([p2, p3], Stroke::new(1.5_f32, stroke_color));
    painter.line_segment([p3, p4], Stroke::new(1.5_f32, stroke_color));
}
