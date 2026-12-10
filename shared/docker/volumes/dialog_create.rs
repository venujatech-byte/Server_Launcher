//! Draw the name and local driver for a new volume.

use egui::Ui;

pub(super) fn render(ui: &mut Ui, name: &mut String) {
    ui.label("Name");
    ui.add(
        egui::TextEdit::singleline(name)
            .hint_text("application-data")
            .char_limit(255),
    );
    ui.label("Driver: local");
}
