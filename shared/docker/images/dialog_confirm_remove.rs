//! Draws the selected image or tag and the scope of its removal.

use crate::docker::page;
use egui::Ui;

pub(super) fn render(ui: &mut Ui, selection: &str, tag_only: bool) {
    ui.label(selection);
    if tag_only {
        ui.label("Docker will keep the other tags and image layers.");
    } else {
        ui.colored_label(page::theme(ui).warning, "This removes the image from the selected engine.");
    }
}
