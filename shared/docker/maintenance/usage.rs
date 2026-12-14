//! Present Docker's usage totals and category breakdown.

use super::backend::{count, Usage};
use crate::docker::{page, ui_kit};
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

fn amount(value: Option<u64>) -> String {
    value.map_or_else(|| "Unavailable".into(), display_bytes)
}

pub(super) fn summary(ui: &mut Ui, rows: &[Usage]) {
    let p = page::theme(ui);
    let used = sum(rows.iter().map(|row| row.size.value));
    let reclaimable = sum(rows.iter().map(|row| row.reclaimable.value));
    ui_kit::form_section(ui, |ui| {
        let metric = |ui: &mut Ui, label, total, color, percent| {
            ui.colored_label(p.text_muted, label);
            // Start from a row height, not the enclosing scroll area's height.
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(amount(total))
                        .color(color)
                        .size(23.0)
                        .strong(),
                );
                if let Some(percent) = percent {
                    ui_kit::chip(ui, &format!("{percent:.0}%"), p.warning);
                }
            });
        };
        let used_metric = |ui: &mut Ui| {
            metric(ui, "Used on this engine", used, p.text_primary, None);
        };
        let reclaimable_metric = |ui: &mut Ui| {
            let percent = reclaimable
                .zip(used)
                .map(|(part, total)| share(part, total) * 100.0);
            metric(ui, "Can be reclaimed", reclaimable, p.warning, percent);
        };
        if ui.available_width() >= 320.0 {
            ui.columns(2, |columns| {
                used_metric(&mut columns[0]);
                reclaimable_metric(&mut columns[1]);
            });
        } else {
            used_metric(ui);
            ui.add_space(3.0);
            reclaimable_metric(ui);
        }
        ui.add_space(3.0);
        let (track, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 10.0), egui::Sense::hover());
        ui.painter().rect_filled(track, 5.0, p.bg_button);
        if let Some(used) = used.filter(|&used| used > 0) {
            let mut left = track.left();
            for row in rows {
                let width = track.width() * share(row.size.value.unwrap_or_default(), used);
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
                let mut entry = egui::text::LayoutJob::default();
                let font = egui::TextStyle::Small.resolve(ui.style());
                entry.append(
                    "●  ",
                    0.0,
                    egui::TextFormat::simple(font.clone(), category_color(&row.kind, &p)),
                );
                let label = format!("{} {}", row.kind, amount(row.size.value));
                entry.append(
                    &label,
                    0.0,
                    egui::TextFormat::simple(font, ui.visuals().text_color()),
                );
                ui.add(egui::Label::new(entry).truncate())
                    .on_hover_text(label);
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
                ["Type", "Total", "Active", "Size", "Reclaimable"],
                widths,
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
                                    page::truncated(ui, RichText::new(&row.kind).strong())
                                        .on_hover_text(&row.kind);
                                },
                            );
                            page::cell(ui, &count(&row.total_count), widths[1], p.text_primary);
                            page::cell(ui, &count(&row.active), widths[2], p.text_primary);
                            page::table_label(
                                ui,
                                widths[3],
                                egui::Label::new(RichText::new(amount(row.size.value)).strong()),
                            )
                            .on_hover_text(&row.size.raw);
                            page::column(ui, widths[4], reclaim_height, |ui| {
                                let fraction = row
                                    .reclaimable
                                    .value
                                    .zip(row.size.value)
                                    .map(|(part, total)| share(part, total));
                                let heading = match fraction {
                                    Some(fraction) => format!(
                                        "{}  ·  {:.0}%",
                                        amount(row.reclaimable.value),
                                        fraction * 100.0
                                    ),
                                    None => amount(row.reclaimable.value),
                                };
                                ui.add(egui::Label::new(heading).truncate())
                                    .on_hover_text(&row.reclaimable.raw);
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
