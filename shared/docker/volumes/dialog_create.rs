//! Draw the name and local driver for a new volume.

use crate::docker::ui_kit::{form_section, resource_fields};
use egui::Ui;

pub(super) fn render(ui: &mut Ui, name: &mut String) {
    form_section(ui, |ui| resource_fields(ui, name, "application-data", "local"));
}
