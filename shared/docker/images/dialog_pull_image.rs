//! Draws the searchable catalog and exact reference for a pull.

use super::catalog::Catalog;
use crate::docker::{
    ui_kit::{form_label, form_section, form_text},
    Engine,
};
use egui::Ui;

pub(super) fn render(ui: &mut Ui, engine: &Engine, catalog: &mut Catalog, input: &mut String) {
    form_section(ui, |ui| catalog.render(ui, engine, input));
    form_section(ui, |ui| {
        form_label(ui, "Image reference");
        form_text(ui, input, "nginx:alpine").on_hover_text(input.as_str());
        if let Engine::Remote(remote) = engine {
            form_label(
                ui,
                &format!(
                    "The image is downloaded to the engine on {}.",
                    remote.host.name
                ),
            );
        }
    });
}
