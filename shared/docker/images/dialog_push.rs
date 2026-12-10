//! Draws the destination reviewed before a registry push.

use egui::Ui;
use super::registry::Destination;

pub(super) fn render(ui: &mut Ui, destination: &str) {
    if let Some(target) = Destination::parse(destination) {
        ui.label(format!("Registry: {}", target.registry));
        ui.label(format!("Repository: {}", target.repository));
        ui.label(format!("Tag: {}", target.tag));
    }
}
