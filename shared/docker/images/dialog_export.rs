//! Draws the image archive export review.

use egui::Ui;
use std::path::Path;

pub(super) fn render(ui: &mut Ui, path: &Path, reference: &str) {
    ui.label(format!("Image: {reference}"));
    ui.label(path.display().to_string());
    ui.label("Choose a new file. The archive preserves the image ID. Apply a tag after import.");
}
