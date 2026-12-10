//! Draws the new image tag prompt.

use egui::{TextEdit, Ui};

pub(super) fn render(ui: &mut Ui, source: &str, input: &mut String) {
    ui.label(format!("Source image: {source}"));
    ui.label("New repository and tag");
    ui.add(TextEdit::singleline(input).hint_text("my-image:latest"));
}
