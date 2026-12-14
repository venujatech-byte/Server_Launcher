fn draw_wifi_realtime_waveform(
    ui: &mut Ui,
    height: f32,
    rx_history: &VecDeque<f32>,
    tx_history: &VecDeque<f32>,
    accent: Color32,
) {
    let (response, painter) = ui.allocate_painter(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let rect = response.rect;

    painter.rect_filled(rect, Rounding::same(6.0), Color32::from_rgb(10, 15, 29));

    let n = rx_history.len().max(tx_history.len());
    if n < 2 {
        return;
    }

    // Dynamic scale ceiling calculation from current throughput telemetry (values are in MB/s)
    let observed_max = rx_history
        .iter()
        .chain(tx_history.iter())
        .copied()
        .fold(0.0_f32, f32::max);
    let scale_max = if observed_max <= 0.5 {
        1.0_f32
    } else if observed_max <= 2.0 {
        2.5_f32
    } else if observed_max <= 5.0 {
        5.0_f32
    } else if observed_max <= 10.0 {
        10.0_f32
    } else if observed_max <= 25.0 {
        25.0_f32
    } else if observed_max <= 50.0 {
        50.0_f32
    } else if observed_max <= 100.0 {
        100.0_f32
    } else {
        (observed_max * 1.25).ceil()
    };

    let left_offset = 55.0_f32;
    let right_offset = 35.0_f32;
    let y_top = rect.top() + 14.0;
    let y_base = rect.bottom() - 14.0;
    let plot_h = (y_base - y_top).max(20.0);

    // Subtle horizontal grid lines at 100%, 50%, 0%
    let levels = [
        (1.0_f32, format!("{:.1} MB/s", scale_max), ""),
        (0.5_f32, format!("{:.1} MB/s", scale_max * 0.5), ""),
        (0.0_f32, "0 B/s".to_string(), "Now"),
    ];

    for (pct, left_label, right_label) in levels {
        let y = y_base - plot_h * pct;
        painter.line_segment(
            [
                egui::pos2(rect.left() + left_offset, y),
                egui::pos2(rect.right() - right_offset, y),
            ],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 8)),
        );
        painter.text(
            egui::pos2(rect.left() + 8.0, y),
            egui::Align2::LEFT_CENTER,
            left_label,
            egui::FontId::monospace(8.0),
            Color32::from_rgb(100, 116, 139),
        );
        painter.text(
            egui::pos2(rect.right() - 6.0, y),
            egui::Align2::RIGHT_CENTER,
            right_label,
            egui::FontId::monospace(8.0),
            Color32::from_rgb(100, 116, 139),
        );
    }

    let graph_w = (rect.width() - left_offset - right_offset).max(20.0);
    let step_x = graph_w / (n - 1) as f32;

    // 1. RX Points (Electric Cyan with gradient mesh underneath)
    let rx_pts: Vec<egui::Pos2> = rx_history
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = rect.left() + left_offset + i as f32 * step_x;
            let norm = (v / scale_max).clamp(0.0, 1.0);
            let y = y_base - norm * plot_h;
            egui::pos2(x, y)
        })
        .collect();

    let mut mesh_rx = egui::Mesh::default();
    for i in 0..(rx_pts.len() - 1) {
        let p1 = rx_pts[i];
        let p2 = rx_pts[i + 1];
        let b1 = egui::pos2(p1.x, y_base);
        let b2 = egui::pos2(p2.x, y_base);
        let idx = mesh_rx.vertices.len() as u32;
        let c_top = accent_with_alpha(accent, 35);
        let c_bot = accent_with_alpha(accent, 2);
        mesh_rx.vertices.push(egui::epaint::Vertex {
            pos: p1,
            uv: egui::epaint::WHITE_UV,
            color: c_top,
        });
        mesh_rx.vertices.push(egui::epaint::Vertex {
            pos: p2,
            uv: egui::epaint::WHITE_UV,
            color: c_top,
        });
        mesh_rx.vertices.push(egui::epaint::Vertex {
            pos: b2,
            uv: egui::epaint::WHITE_UV,
            color: c_bot,
        });
        mesh_rx.vertices.push(egui::epaint::Vertex {
            pos: b1,
            uv: egui::epaint::WHITE_UV,
            color: c_bot,
        });
        mesh_rx
            .indices
            .extend_from_slice(&[idx, idx + 1, idx + 2, idx, idx + 2, idx + 3]);
    }
    painter.add(egui::Shape::mesh(mesh_rx));

    for i in 0..(rx_pts.len() - 1) {
        painter.line_segment([rx_pts[i], rx_pts[i + 1]], Stroke::new(2.0_f32, accent));
    }

    // 2. TX Points (Slate / Light Gray line)
    let tx_pts: Vec<egui::Pos2> = tx_history
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = rect.left() + left_offset + i as f32 * step_x;
            let norm = (v / scale_max).clamp(0.0, 1.0);
            let y = y_base - norm * plot_h;
            egui::pos2(x, y)
        })
        .collect();

    for i in 0..(tx_pts.len() - 1) {
        painter.line_segment(
            [tx_pts[i], tx_pts[i + 1]],
            Stroke::new(1.6_f32, Color32::from_rgb(203, 213, 225)),
        );
    }

    // Glowing endpoint indicators at "Now"
    if let Some(&last_tx) = tx_pts.last() {
        painter.circle_filled(last_tx, 3.5, Color32::from_rgb(203, 213, 225));
    }
    if let Some(&last_rx) = rx_pts.last() {
        painter.circle_filled(last_rx, 6.0, accent_with_alpha(accent, 90));
        painter.circle_filled(last_rx, 3.5, Color32::from_rgb(241, 245, 249));
    }
}

fn thermal_samples_connected(previous: Instant, current: Instant, interval_secs: u32) -> bool {
    interval_secs > 0
        && current
            .checked_duration_since(previous)
            .is_some_and(|elapsed| {
                elapsed <= Duration::from_secs((interval_secs as u64 * 3).max(5))
            })
}

#[cfg(test)]
mod thermal_history_gap_tests {
    use super::*;
    #[test]
    fn missed_and_manual_samples_do_not_form_continuous_lines() {
        let now = Instant::now();
        assert!(thermal_samples_connected(
            now,
            now + Duration::from_secs(2),
            1
        ));
        assert!(!thermal_samples_connected(
            now,
            now + Duration::from_secs(6),
            1
        ));
        assert!(!thermal_samples_connected(
            now,
            now + Duration::from_secs(2),
            0
        ));
        assert!(!thermal_samples_connected(
            now,
            now - Duration::from_secs(1),
            1
        ));
    }
}

fn draw_thermal_dual_waveform(
    ui: &mut Ui,
    height: f32,
    samples: &VecDeque<(Instant, f32, f32)>,
    accent: Color32,
    interval_secs: u32,
) {
    let (response, painter) = ui.allocate_painter(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let rect = response.rect;
    painter.rect_filled(rect, Rounding::same(6.0), Color32::from_rgb(10, 14, 22));
    let plot = rect.shrink2(egui::vec2(12.0, 14.0));
    for ratio in [0.25_f32, 0.5, 0.75] {
        let y = plot.bottom() - ratio * plot.height();
        draw_dotted_hline(
            &painter,
            y,
            plot.left(),
            plot.right(),
            Stroke::new(1.0_f32, Color32::from_white_alpha(12)),
            4.0,
            4.0,
        );
    }
    let Some(latest) = samples.back().map(|sample| sample.0) else {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Waiting for temperature samples",
            egui::FontId::proportional(11.0),
            Color32::from_rgb(148, 163, 184),
        );
        return;
    };
    let ceiling = samples
        .iter()
        .flat_map(|sample| [sample.1, sample.2])
        .filter(|value| value.is_finite())
        .fold(100.0_f32, f32::max)
        + 5.0;
    let mut any_reading = false;
    for (channel, color) in [(0, accent), (1, Color32::from_rgb(148, 163, 184))] {
        let mut previous: Option<(Instant, egui::Pos2)> = None;
        for &(timestamp, cpu, gpu) in samples {
            let value = if channel == 0 { cpu } else { gpu };
            if !value.is_finite() {
                previous = None;
                continue;
            }
            any_reading = true;
            let age = latest.saturating_duration_since(timestamp).as_secs_f32();
            let point = egui::pos2(
                plot.right() - (age / 60.0).clamp(0.0, 1.0) * plot.width(),
                plot.bottom() - (value / ceiling).clamp(0.0, 1.0) * plot.height(),
            );
            if let Some((_, last)) = previous.filter(|(last_time, _)| {
                thermal_samples_connected(*last_time, timestamp, interval_secs)
            }) {
                if channel == 0 {
                    let mut mesh = egui::Mesh::default();
                    for (pos, color) in [
                        (last, accent_with_alpha(color, 40)),
                        (point, accent_with_alpha(color, 40)),
                        (
                            egui::pos2(point.x, plot.bottom()),
                            accent_with_alpha(color, 2),
                        ),
                        (
                            egui::pos2(last.x, plot.bottom()),
                            accent_with_alpha(color, 2),
                        ),
                    ] {
                        mesh.vertices.push(egui::epaint::Vertex {
                            pos,
                            uv: egui::epaint::WHITE_UV,
                            color,
                        });
                    }
                    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
                    painter.add(egui::Shape::mesh(mesh));
                }
                painter.line_segment(
                    [last, point],
                    Stroke::new(if channel == 0 { 2.2_f32 } else { 1.8_f32 }, color),
                );
            }
            previous = Some((timestamp, point));
        }
        if let Some((_, point)) = previous {
            painter.circle_filled(point, 3.0, color);
        }
    }
    if !any_reading {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Temperature readings unavailable",
            egui::FontId::proportional(11.0),
            Color32::from_rgb(148, 163, 184),
        );
    }
}
