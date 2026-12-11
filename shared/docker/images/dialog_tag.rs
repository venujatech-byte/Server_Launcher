//! Draws the new image tag prompt.

use crate::docker::ui_kit::{form_label, form_section, form_text};
use egui::{Label, RichText, Ui};

pub(super) fn render(ui: &mut Ui, source: &str, input: &mut String) {
    form_section(ui, |ui| {
        form_label(ui, "Source image");
        ui.add(Label::new(RichText::new(source).monospace()).truncate())
            .on_hover_text(source);
        ui.add_space(4.0);
        form_label(ui, "New repository and tag");
        form_text(ui, input, "my-image:latest");
    });
}
