//! Draws the searchable catalog and exact reference for a pull.

use egui::{TextEdit, Ui};
use crate::docker::Engine;
use super::catalog::Catalog;

pub(super) fn render(ui: &mut Ui, engine: &Engine, catalog: &mut Catalog, input: &mut String) {
    catalog.render(ui, engine, input);
    ui.add_space(4.0);
    ui.label("Image reference");
    ui.add(TextEdit::singleline(input).hint_text("nginx:alpine"))
        .on_hover_text(input.as_str());
}
