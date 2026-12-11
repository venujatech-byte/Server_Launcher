//! Draw the name and local driver for a new volume.

use crate::docker::{
    page,
    ui_kit::{chip, form_label, form_section},
};
use egui::Ui;

pub(super) fn render(ui: &mut Ui, name: &mut String) {
    form_section(ui, |ui| {
        form_label(ui, "Name");
        ui.add_sized(
            [ui.available_width(), ui.spacing().interact_size.y],
            egui::TextEdit::singleline(name)
                .font(egui::TextStyle::Monospace)
                .hint_text("application-data")
                .char_limit(255),
        );
        form_label(
            ui,
            "Use letters, numbers, underscores, dots, or dashes. Start with a letter or number.",
        );
        ui.horizontal(|ui| {
            form_label(ui, "Driver");
            chip(ui, "local", page::theme(ui).text_secondary);
        });
    });
}
