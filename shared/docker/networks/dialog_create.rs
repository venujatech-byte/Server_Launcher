//! Draw the name and driver for a new network.

use crate::docker::ui_kit::{form_label, form_section, resource_fields};
use egui::Ui;

pub(super) fn render(ui: &mut Ui, name: &mut String) {
    form_section(ui, |ui| {
        resource_fields(ui, name, "application-network", "bridge");
        form_label(
            ui,
            &format!(
                "{}  Docker assigns the subnet and gateway.",
                crate::lucide::INFO
            ),
        );
    });
}
