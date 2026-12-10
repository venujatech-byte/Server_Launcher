//! Draws the selected image layers.

use egui::Ui;
use serde_json::Value;
use super::view::tile;

pub(super) fn render(ui: &mut Ui, info: &Value) {
    let layers = info["RootFS"]["Layers"].as_array();
    if let Some(layers) = layers.filter(|layers| !layers.is_empty()) {
        for (index, layer) in layers.iter().enumerate() {
            tile(
                ui,
                &format!("Layer {}", index + 1),
                layer.as_str().unwrap_or("Unavailable"),
            );
        }
    } else {
        ui.label("No filesystem layers reported.");
    }
}
