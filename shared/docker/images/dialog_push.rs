//! Draws the registry destination for push and login.

use super::registry::Destination;
use crate::docker::ui_kit::{form_label, form_section};
use egui::{Label, RichText, Ui};

pub(super) fn render(ui: &mut Ui, destination: &str) {
    if let Some(target) = Destination::parse(destination) {
        form_section(ui, |ui| {
            egui::Grid::new("registry-destination")
                .spacing([16.0, 5.0])
                .show(ui, |ui| {
                    for (label, value) in [
                        ("Registry", target.registry),
                        ("Repository", target.repository.as_ref()),
                        ("Tag", target.tag),
                    ] {
                        form_label(ui, label);
                        ui.add(Label::new(RichText::new(value).monospace()).truncate())
                            .on_hover_text(value);
                        ui.end_row();
                    }
                });
        });
    }
}
