//! Draw the affected volume and the consequences of removal.

use crate::docker::page;
use egui::{RichText, Ui};

pub(super) fn render(ui: &mut Ui, name: &str) {
    ui.label(RichText::new(name).strong());
    ui.colored_label(
        page::theme(ui).warning,
        "Removing this volume permanently deletes its data.",
    );
    ui.label("Docker will recheck that no containers are attached.");
}
