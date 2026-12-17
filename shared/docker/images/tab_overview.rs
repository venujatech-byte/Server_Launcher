//! Draws the selected image overview.

use super::view::tile;
use crate::docker::page;
use egui::{RichText, Ui};
use serde_json::Value;

pub(super) fn render(
    ui: &mut Ui,
    id: &str,
    info: &Value,
    dependents: Option<&[String]>,
    repository: &str,
    tag: &str,
) {
    let os = info["Os"].as_str().unwrap_or("Unavailable");
    let arch = info["Architecture"].as_str().unwrap_or("Unavailable");
    let size = info["Size"].as_u64().map_or_else(
        || "Unavailable".to_owned(),
        |size| format!("{:.1} MiB", size as f64 / 1_048_576.0),
    );
    for row in [
        [
            ("Image ID", info["Id"].as_str().unwrap_or(id)),
            ("Platform", &format!("{os}/{arch}")),
        ],
        [
            ("Created", info["Created"].as_str().unwrap_or("Unavailable")),
            ("Size", &size),
        ],
    ] {
        if ui.available_width() >= 290.0 {
            ui.columns(2, |columns| {
                for (column, (label, value)) in columns.iter_mut().zip(row) {
                    tile(column, label, value);
                }
            });
        } else {
            for (label, value) in row {
                tile(ui, label, value);
            }
        }
    }

    let p = page::theme(ui);
    ui.add_space(9.0);
    ui.strong("Used by");
    match dependents {
        Some(names) if !names.is_empty() => {
            let image = format!("{repository}:{tag}");
            for name in names {
                egui::Frame::none()
                    .fill(p.bg_subtle)
                    .rounding(8.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let width = ui.available_width() * 0.58;
                            page::cell(ui, name, width, p.text_primary);
                            let remaining = ui.available_width();
                            page::cell(ui, &image, remaining, p.text_muted);
                        });
                    });
            }
            egui::Frame::none()
                .fill(p.warning_subtle)
                .rounding(8.0)
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let count = names.len();
                    let noun = if count == 1 {
                        "container"
                    } else {
                        "containers"
                    };
                    ui.label(
                        RichText::new(format!("This image is in use by {count} {noun}."))
                            .strong()
                            .color(p.warning),
                    );
                    ui.label("The last tag is protected while containers use the image.");
                });
        }
        Some(_) => {
            ui.colored_label(p.text_muted, "No containers use this image.");
        }
        None => {
            ui.colored_label(p.text_muted, "Container usage is unavailable.");
        }
    }
}
