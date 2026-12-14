fn draw_dotted_hline(
    painter: &egui::Painter,
    y: f32,
    x_start: f32,
    x_end: f32,
    stroke: Stroke,
    dash_len: f32,
    gap_len: f32,
) {
    let mut x = x_start;
    while x < x_end {
        let seg_end = (x + dash_len).min(x_end);
        painter.line_segment([egui::pos2(x, y), egui::pos2(seg_end, y)], stroke);
        x += dash_len + gap_len;
    }
}
