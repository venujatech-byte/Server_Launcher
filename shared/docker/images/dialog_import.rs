//! Draws the image archive import review.

use crate::docker::page;
use egui::Ui;
use std::path::Path;

pub(super) fn render(ui: &mut Ui, path: &Path) {
    ui.label("Load this archive into the selected engine.");
    ui.label(path.display().to_string());
    ui.colored_label(page::theme(ui).warning, "Existing tags in the archive may replace tags on this engine.");
}
