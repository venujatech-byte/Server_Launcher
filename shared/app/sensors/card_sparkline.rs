fn card_sparkline_empty_state(history: &[f32]) -> Option<&'static str> {
    let samples = history.iter().filter(|value| value.is_finite()).count();
    match (history.is_empty(), samples) {
        (true, _) => Some("No history"),
        (false, 0) => Some("Unavailable"),
        (false, 1) => Some("Collecting history…"),
        _ => None,
    }
}

#[cfg(test)]
mod card_sparkline_state_tests {
    #[test]
    fn missing_samples_are_not_rendered_as_empty_or_zero_history() {
        assert_eq!(super::card_sparkline_empty_state(&[]), Some("No history"));
        assert_eq!(super::card_sparkline_empty_state(&[f32::NAN, f32::NAN]), Some("Unavailable"));
        assert_eq!(super::card_sparkline_empty_state(&[f32::NAN, 0.0]), Some("Collecting history…"));
        assert_eq!(super::card_sparkline_empty_state(&[0.0, 1.0]), None);
    }
}

fn draw_card_sparkline(
    ui: &mut Ui,
    height: f32,
    history: &[f32],
    max_val: f32,
    dotted_ratio: Option<f32>,
    color: Color32,
) {
    let (response, painter) = ui.allocate_painter(egui::vec2(ui.available_width(), height), egui::Sense::hover());
    let rect = response.rect;

    let mut samples = history.iter().copied().filter(|value| value.is_finite());
    if let Some(value) = samples.next() {
        if samples.next().is_none() {
            let ratio = (value / max_val.max(1.0)).clamp(0.02, 0.98);
            let y = rect.bottom() - ratio * (rect.height() - 4.0);
            painter.circle_filled(egui::pos2(rect.right() - 3.0, y), 2.5, color);
            return;
        }
    }
    if let Some(state) = card_sparkline_empty_state(history) {
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, state, egui::FontId::monospace(9.0), ui.visuals().weak_text_color());
        return;
    }

    if let Some(ratio) = dotted_ratio {
        let y = rect.bottom() - rect.height() * ratio.clamp(0.05, 0.95);
        draw_dotted_hline(
            &painter,
            y,
            rect.left(),
            rect.right(),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(100, 116, 139, 70)),
            4.0,
            3.0,
        );
    }

    let n = history.len();

    let step_x = rect.width() / (n - 1) as f32;
    let pts: Vec<Option<egui::Pos2>> = history
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            if !v.is_finite() { return None; }
            let x = rect.left() + i as f32 * step_x;
            let norm = (v / max_val.max(1.0)).clamp(0.02, 0.98);
            let y = rect.bottom() - norm * (rect.height() - 4.0);
            Some(egui::pos2(x, y))
        })
        .collect();

    let mut mesh = egui::Mesh::default();
    let c_top = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 40);
    let c_bot = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 2);
    for i in 0..(pts.len() - 1) {
        let (Some(p1), Some(p2)) = (pts[i], pts[i + 1]) else { continue; };
        let b1 = egui::pos2(p1.x, rect.bottom());
        let b2 = egui::pos2(p2.x, rect.bottom());
        let idx = mesh.vertices.len() as u32;
        mesh.vertices.push(egui::epaint::Vertex { pos: p1, uv: egui::epaint::WHITE_UV, color: c_top });
        mesh.vertices.push(egui::epaint::Vertex { pos: p2, uv: egui::epaint::WHITE_UV, color: c_top });
        mesh.vertices.push(egui::epaint::Vertex { pos: b2, uv: egui::epaint::WHITE_UV, color: c_bot });
        mesh.vertices.push(egui::epaint::Vertex { pos: b1, uv: egui::epaint::WHITE_UV, color: c_bot });
        mesh.indices.extend_from_slice(&[idx, idx + 1, idx + 2, idx, idx + 2, idx + 3]);
    }
    painter.add(egui::Shape::mesh(mesh));

    for i in 0..(pts.len() - 1) {
        if let (Some(first), Some(second)) = (pts[i], pts[i + 1]) {
            painter.line_segment([first, second], Stroke::new(1.8_f32, color));
        }
    }
}
