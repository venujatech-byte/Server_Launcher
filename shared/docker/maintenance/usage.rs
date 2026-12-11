//! Present Docker's usage totals and category breakdown.

use super::backend::{count, Usage};
use crate::docker::{page, parse_formatted_bytes, ui_kit};
use egui::{Color32, RichText, Ui};

fn category_color(kind: &str, p: &crate::theme::ThemePalette) -> Color32 {
    match kind {
        "Images" => p.info,
        "Containers" => p.success,
        "Local Volumes" => p.warning,
        "Build Cache" => Color32::from_rgb(167, 139, 250),
        _ => p.text_muted,
    }
}

fn size_text(raw: &str) -> &str {
    raw.split_once(" (").map_or(raw, |(size, _)| size).trim()
}

pub(super) fn bytes(raw: &str) -> Option<u64> {
    parse_formatted_bytes(size_text(raw)).value
}

fn display_bytes(bytes: u64) -> String {
    let mut value = bytes as f64;
    for unit in ["B", "kB", "MB", "GB", "TB", "PB"] {
        if value < 1000.0 || unit == "PB" {
            let number = if unit == "B" {
                format!("{value:.0}")
            } else {
                let decimal = format!("{value:.2}");
                decimal
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned()
            };
            return format!("{number} {unit}");
        }
        value /= 1000.0;
    }
    unreachable!()
}

pub(super) fn share(part: u64, total: u64) -> f32 {
    if total == 0 {
        return 0.0;
    }
    (part.min(total) as f64 / total as f64) as f32
}

fn sum(values: impl Iterator<Item = Option<u64>>) -> Option<u64> {
    values
        .into_iter()
        .try_fold(0_u64, |total, item| total.checked_add(item?))
}

fn amount(raw: &str) -> String {
    bytes(raw).map_or_else(|| "Unavailable".into(), display_bytes)
}

pub(super) fn summary(ui: &mut Ui, rows: &[Usage]) {
    let p = page::theme(ui);
    let used = sum(rows.iter().map(|row| bytes(&row.size)));
    let reclaimable = sum(rows.iter().map(|row| bytes(&row.reclaimable)));
    ui_kit::form_section(ui, |ui| {
        ui.columns(2, |columns| {
            let value =
                |total: Option<u64>| total.map_or_else(|| "Unavailable".into(), display_bytes);
            columns[0].label(RichText::new("Used on this engine").color(p.text_muted));
            columns[0].label(RichText::new(value(used)).size(23.0).strong());
            columns[1].with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                ui.label(RichText::new("Can be reclaimed").color(p.text_muted));
                ui.with_layout(
                    egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
                    |ui| {
                        if let Some((used, reclaimable)) = used.zip(reclaimable) {
                            ui_kit::chip(
                                ui,
                                &format!("{:.0}%", share(reclaimable, used) * 100.0),
                                p.warning,
                            );
                        }
                        ui.label(
                            RichText::new(value(reclaimable))
                                .color(p.warning)
                                .size(23.0)
                                .strong(),
                        );
                    },
                );
            });
        });
        ui.add_space(3.0);
        let (track, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 10.0), egui::Sense::hover());
        ui.painter().rect_filled(track, 5.0, p.bg_button);
        if let Some(used) = used.filter(|&used| used > 0) {
            let mut left = track.left();
            for row in rows {
                let width = track.width() * share(bytes(&row.size).unwrap_or_default(), used);
                let right = (left + width).min(track.right());
                if right > left {
                    let segment = egui::Rect::from_min_max(
                        egui::pos2(left, track.top()),
                        egui::pos2(right, track.bottom()),
                    );
                    ui.painter()
                        .rect_filled(segment, 2.0, category_color(&row.kind, &p));
                }
                left = right;
            }
        }
        ui.horizontal_wrapped(|ui| {
            for row in rows {
                ui.horizontal(|ui| {
                    ui.colored_label(category_color(&row.kind, &p), "●");
                    ui.label(RichText::new(format!("{} {}", row.kind, amount(&row.size))).small());
                });
            }
        });
    });
}

pub(super) fn table(ui: &mut Ui, rows: &[Usage]) {
    let width = ui.available_width().max(420.0);
    egui::ScrollArea::horizontal()
        .id_salt("disk-usage-table")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_width(width);
            let p = page::theme(ui);
            let content = width - 20.0 - 4.0 * ui.spacing().item_spacing.x;
            let widths = [0.32, 0.11, 0.11, 0.17, 0.29].map(|fraction| content * fraction);
            page::table_header(
                ui,
                &[
                    ("Type", widths[0]),
                    ("Total", widths[1]),
                    ("Active", widths[2]),
                    ("Size", widths[3]),
                    ("Reclaimable", widths[4]),
                ],
            );
            let centered = egui::Layout::left_to_right(egui::Align::Center);
            let label_height = ui.text_style_height(&egui::TextStyle::Body);
            let reclaim_height = label_height + ui.spacing().item_spacing.y + 4.0;
            for row in rows {
                ui_kit::detail_card(ui, |ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 30.0_f32.max(reclaim_height)),
                        centered,
                        |ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(widths[0], label_height),
                                centered,
                                |ui| {
                                    ui.set_min_width(widths[0]);
                                    ui.colored_label(category_color(&row.kind, &p), "●");
                                    ui.add(
                                        egui::Label::new(RichText::new(&row.kind).strong())
                                            .truncate(),
                                    )
                                    .on_hover_text(&row.kind);
                                },
                            );
                            page::cell(ui, &count(&row.total_count), widths[1], p.text_primary);
                            page::cell(ui, &count(&row.active), widths[2], p.text_primary);
                            page::table_label(
                                ui,
                                widths[3],
                                egui::Label::new(RichText::new(amount(&row.size)).strong()),
                            )
                            .on_hover_text(&row.size);
                            page::column(ui, widths[4], reclaim_height, |ui| {
                                let fraction = bytes(&row.reclaimable)
                                    .zip(bytes(&row.size))
                                    .map(|(part, total)| share(part, total));
                                let heading = match fraction {
                                    Some(fraction) => format!(
                                        "{}  ·  {:.0}%",
                                        amount(&row.reclaimable),
                                        fraction * 100.0
                                    ),
                                    None => amount(&row.reclaimable),
                                };
                                ui.add(egui::Label::new(heading).truncate())
                                    .on_hover_text(&row.reclaimable);
                                let (track, _) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 4.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(track, 2.0, p.bg_button);
                                if let Some(fraction) = fraction.filter(|&fraction| fraction > 0.0)
                                {
                                    let mut fill = track;
                                    fill.set_width(track.width() * fraction);
                                    ui.painter().rect_filled(fill, 2.0, p.warning);
                                }
                            });
                        },
                    );
                });
            }
        });
}
