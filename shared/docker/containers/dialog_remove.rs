//! Draw the storage warning for a container removal review.

use crate::docker::page;
use egui::Ui;

pub(super) fn render(ui: &mut Ui) {
    ui.colored_label(
        page::theme(ui).warning,
        "Removing the container deletes its writable layer. Volumes are kept.",
    );
}
