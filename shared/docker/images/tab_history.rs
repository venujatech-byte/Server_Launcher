//! Draws image history and its loading and error states.

use crate::docker::page;
use egui::Ui;
use serde_json::Value;
use super::view::tile;

pub(super) fn render(ui: &mut Ui, history: Option<&Result<Vec<Value>, String>>) {
    match history {
        Some(Ok(rows)) if rows.is_empty() => {
            ui.label("Docker returned no image history.");
        }
        Some(Ok(rows)) => {
            for row in rows {
                tile(
                    ui,
                    row["CreatedSince"].as_str().unwrap_or("Build step"),
                    row["CreatedBy"].as_str().unwrap_or("Unavailable"),
                );
            }
        }
        Some(Err(error)) => {
            ui.colored_label(page::theme(ui).danger, error);
        }
        None => {
            ui.spinner();
        }
    }
}
