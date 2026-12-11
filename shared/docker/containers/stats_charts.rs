//! Plot the samples actually received from Docker over a bounded time window.

use super::stats_backend::Sample;
use crate::docker::{page, FormattedValue};
use egui::{Color32, Pos2, Rect, RichText, Ui};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const MAX_GAP: Duration = Duration::from_secs(12);

pub(super) fn render(
    ui: &mut Ui,
    history: &VecDeque<(Instant, Sample)>,
    window: Duration,
    paused: bool,
) {
    let latest = history.back();
    let end = if paused {
        latest.map_or_else(Instant::now, |(at, _)| *at)
    } else {
        Instant::now()
    };
    let mut points = Vec::new();
    let mut previous = None;
    for (at, sample) in history {
        let age = end.saturating_duration_since(*at);
        let rates = |field: fn(&Sample) -> Option<[u64; 2]>| {
            previous.and_then(|(before, prior)| {
                rate(field(prior)?, field(sample)?, at.duration_since(before))
            })
        };
        if age <= window {
            let memory = sample.memory.value.and_then(|[used, limit]| {
                (limit > 0).then_some(100.0 * used as f64 / limit as f64)
            });
            points.push(Point {
                x: 1.0 - age.as_secs_f32() / window.as_secs_f32(),
                cpu: sample.cpu.value,
                memory,
                network: rates(|sample| sample.network.value),
                block: rates(|sample| sample.block.value),
                connect: previous.is_some_and(|(before, _)| at.duration_since(before) <= MAX_GAP),
            });
        }
        previous = Some((*at, sample));
    }
    let p = page::theme(ui);
    let peak = points.iter().filter_map(|point| point.cpu).reduce(f64::max);
    let percentage = points.last().and_then(|point| point.memory);
    let sample = latest.map(|(_, sample)| sample);
    let card = [
        Metric {
            label: "CPU",
            value: sample
                .and_then(|s| s.cpu.value)
                .map_or_else(|| "Unavailable".into(), |cpu| format!("{cpu:.2}%")),
            note: peak.map_or_else(
                || "Waiting for samples".into(),
                |peak| format!("Peak in range  {peak:.2}%"),
            ),
            colors: [p.accent, p.accent],
            minimum: 1.0,
            values: |point| [point.cpu, None],
        },
        Metric {
            label: "Memory",
            value: sample.and_then(|s| reported_pair(&s.memory)).map_or_else(
                || "Unavailable".into(),
                |(used, limit)| format!("{used} of {limit}"),
            ),
            note: percentage.map_or_else(
                || "Waiting for samples".into(),
                |used| format!("{used:.1}% of the limit"),
            ),
            colors: [p.success, p.success],
            minimum: 10.0,
            values: |point| [point.memory, None],
        },
        Metric {
            label: "Network",
            value: sample.and_then(|s| reported_pair(&s.network)).map_or_else(
                || "Unavailable".into(),
                |(down, up)| format!("↓ {down}   ↑ {up}"),
            ),
            note: rate_note(points.last().and_then(|point| point.network), "↓", "↑"),
            colors: [p.accent, p.success],
            minimum: 1.0,
            values: |point| pair(point.network),
        },
        Metric {
            label: "Block I/O",
            value: sample.and_then(|s| reported_pair(&s.block)).map_or_else(
                || "Unavailable".into(),
                |(read, write)| format!("Read {read}   Write {write}"),
            ),
            note: rate_note(points.last().and_then(|point| point.block), "Read", "Write"),
            colors: [p.info, p.text_muted],
            minimum: 1.0,
            values: |point| pair(point.block),
        },
    ];
    let gap = ui.spacing().item_spacing.y;
    let row_height = (ui.available_height() - 2.0 * gap - 8.0) / 2.0;
    let small = ui.text_style_height(&egui::TextStyle::Small);
    let body = ui.text_style_height(&egui::TextStyle::Body);
    let plot_height = (row_height - 14.0 - body - 20.0 - 2.0 * small - 4.0 * gap).clamp(0.0, 82.0);
    for row in card.chunks(2) {
        ui.columns(2, |columns| {
            for (column, metric) in columns.iter_mut().zip(row) {
                egui::Frame::none()
                    .fill(p.bg_subtle)
                    .rounding(12.0)
                    .inner_margin(7.0)
                    .show(column, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(metric.label).color(p.text_muted));
                        ui.add(
                            egui::Label::new(RichText::new(&metric.value).size(17.0).strong())
                                .truncate(),
                        )
                        .on_hover_text(&metric.value);
                        ui.add(
                            egui::Label::new(
                                RichText::new(&metric.note).small().color(p.text_muted),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&metric.note);
                        plot(ui, &points, metric, plot_height);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().interact_size.y = small;
                            ui.label(
                                RichText::new(format!("{} min ago", window.as_secs() / 60))
                                    .small()
                                    .color(p.text_muted),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let label = if paused { "Paused" } else { "Now" };
                                    ui.label(RichText::new(label).small().color(p.text_muted));
                                },
                            );
                        });
                    });
            }
        });
    }
}

struct Point {
    x: f32,
    cpu: Option<f64>,
    memory: Option<f64>,
    network: Option<[f64; 2]>,
    block: Option<[f64; 2]>,
    connect: bool,
}

struct Metric {
    label: &'static str,
    value: String,
    note: String,
    colors: [Color32; 2],
    minimum: f64,
    values: fn(&Point) -> [Option<f64>; 2],
}

fn plot(ui: &mut Ui, points: &[Point], metric: &Metric, height: f32) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let max = points
        .iter()
        .flat_map(|p| (metric.values)(p).into_iter().flatten())
        .fold(metric.minimum, f64::max);
    for (index, color) in metric.colors.into_iter().enumerate() {
        let mut previous = None;
        for point in points {
            let current = (metric.values)(point)[index]
                .map(|value| point_on_plot(rect, point.x, value / max));
            if let Some(current) = current {
                if let Some(previous) = previous.filter(|_| point.connect) {
                    fill_segment(ui, rect.bottom(), previous, current, color);
                    ui.painter()
                        .line_segment([previous, current], egui::Stroke::new(1.4_f32, color));
                } else {
                    ui.painter().circle_filled(current, 1.6, color);
                }
            }
            previous = current;
        }
    }
}

fn point_on_plot(rect: Rect, x: f32, ratio: f64) -> Pos2 {
    egui::pos2(
        rect.left() + x * rect.width(),
        rect.bottom() - 2.0 - ratio as f32 * (rect.height() - 4.0),
    )
}

fn fill_segment(ui: &Ui, bottom: f32, from: Pos2, to: Pos2, color: Color32) {
    let mut fill = egui::Mesh::default();
    for pos in [from, to] {
        fill.colored_vertex(pos, color.gamma_multiply(0.23));
        fill.colored_vertex(egui::pos2(pos.x, bottom), Color32::TRANSPARENT);
    }
    fill.add_triangle(0, 1, 2);
    fill.add_triangle(2, 1, 3);
    ui.painter().add(egui::Shape::mesh(fill));
}

fn pair(value: Option<[f64; 2]>) -> [Option<f64>; 2] {
    value.map_or([None; 2], |[first, second]| [Some(first), Some(second)])
}

fn rate(before: [u64; 2], current: [u64; 2], elapsed: Duration) -> Option<[f64; 2]> {
    if elapsed.is_zero() || elapsed > MAX_GAP {
        return None;
    }
    Some([
        current[0].checked_sub(before[0])? as f64 / elapsed.as_secs_f64(),
        current[1].checked_sub(before[1])? as f64 / elapsed.as_secs_f64(),
    ])
}

pub(super) fn reported_pair(field: &FormattedValue<[u64; 2]>) -> Option<(&str, &str)> {
    field.value?;
    field.raw.split_once('/').map(|(a, b)| (a.trim(), b.trim()))
}

fn rate_value(bytes: f64) -> String {
    if bytes >= 1_000_000.0 {
        format!("{:.1} MB/s", bytes / 1_000_000.0)
    } else if bytes >= 1000.0 {
        format!("{:.1} kB/s", bytes / 1000.0)
    } else {
        format!("{bytes:.0} B/s")
    }
}

fn rate_note(rate: Option<[f64; 2]>, first: &str, second: &str) -> String {
    rate.map_or_else(
        || "Waiting for rate samples".into(),
        |[a, b]| format!("{first} {}   {second} {}", rate_value(a), rate_value(b)),
    )
}

#[cfg(test)]
#[test]
fn rates_reject_counter_resets_and_gaps() {
    assert_eq!(
        rate([3, 7], [5, 13], Duration::from_secs(2)),
        Some([1.0, 3.0])
    );
    assert_eq!(rate([3, 7], [1, 13], Duration::from_secs(2)), None);
    assert_eq!(rate([3, 7], [5, 13], Duration::from_secs(20)), None);
}
