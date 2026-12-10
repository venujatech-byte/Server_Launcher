//! Open an interactive terminal on the selected container and engine.

use crate::docker::{valid_container_id, Engine};
use egui::{RichText, Ui};
use super::exec_backend::open;

pub fn render(
    ui: &mut Ui,
    engine: &Engine,
    engine_name: &str,
    selected: Option<&serde_json::Value>,
    stale: bool,
    error: &mut Option<String>,
) {
    let Some(info) = selected else {
        ui.label("Select a running container to open its shell.");
        return;
    };
    let id = info["Id"].as_str().unwrap_or_default();
    let name = info["Name"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches('/');
    let running = info["State"]["Status"].as_str() == Some("running");
    ui.label(RichText::new(format!("{name} · {engine_name}")).color(crate::docker::page::theme(ui).text_muted));
    let blocked = if stale {
        Some("Refresh the engine connection before opening a shell.")
    } else if !running || !valid_container_id(id) {
        Some("A shell is available for running containers.")
    } else {
        None
    };
    if ui
        .add_enabled(
            blocked.is_none(),
            egui::Button::new("Open shell in terminal"),
        )
        .on_disabled_hover_text(blocked.unwrap_or_default())
        .clicked()
    {
        *error = open(engine, id).err();
    }
    if let Some(reason) = blocked {
        ui.label(reason);
    }
    if let Some(error) = error {
        ui.colored_label(crate::docker::page::theme(ui).danger, error);
    }
}
