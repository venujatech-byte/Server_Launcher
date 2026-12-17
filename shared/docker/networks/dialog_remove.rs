//! Draw the selected network and removal warning.

use crate::docker::page;
use egui::{RichText, Ui};

pub(super) fn render(ui: &mut Ui, name: &str) {
    ui.label(RichText::new(name).strong());
    ui.colored_label(
        page::theme(ui).warning,
        "Removing this network deletes its configuration.",
    );
}
