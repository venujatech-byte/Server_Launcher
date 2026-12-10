//! Draws the selected image overview.

use egui::Ui;
use serde_json::Value;
use super::view::tile;

pub(super) fn render(ui: &mut Ui, id: &str, info: &Value) {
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
                for (column, (label, value)) in columns.iter_mut().zip(row)
                {
                    tile(column, label, value);
                }
            });
        } else {
            for (label, value) in row {
                tile(ui, label, value);
            }
        }
    }
}
