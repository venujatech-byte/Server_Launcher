//! Draw the confirmation for reusing existing Compose resources.

use super::Options;
use crate::docker::page;
use egui::Ui;

pub(super) fn render(ui: &mut Ui, options: &mut Options) {
    ui.colored_label(page::theme(ui).warning, "This name already has labeled resources without containers. Their original Compose files cannot be verified.");
    ui.checkbox(&mut options.reuse, "Reuse these volumes and networks");
}
