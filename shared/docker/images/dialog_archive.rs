//! Draws the import and export archive reviews.

use crate::docker::page;
use egui::Ui;
use std::path::Path;

pub(super) fn import(ui: &mut Ui, path: &Path) {
    ui.label("Load this archive into the selected engine.");
    ui.label(path.display().to_string());
    ui.colored_label(page::theme(ui).warning, "Existing tags in the archive may replace tags on this engine.");
}

pub(super) fn export(ui: &mut Ui, path: &Path, reference: &str) {
    ui.label(format!("Image: {reference}"));
    ui.label(path.display().to_string());
    ui.label("Choose a new file. The archive preserves the image ID. Apply a tag after import.");
}
