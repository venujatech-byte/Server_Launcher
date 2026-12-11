//! Draw the name and driver for a new network.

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
                .hint_text("application-network")
                .char_limit(255),
        );
        form_label(
            ui,
            "Use letters, numbers, underscores, dots, or dashes. Start with a letter or number.",
        );
        ui.horizontal(|ui| {
            form_label(ui, "Driver");
            chip(ui, "bridge", page::theme(ui).text_secondary);
        });
        form_label(
            ui,
            &format!(
                "{}  Docker assigns the subnet and gateway.",
                crate::lucide::INFO
            ),
        );
    });
}
