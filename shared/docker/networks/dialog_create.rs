//! Draw the name and driver for a new network.

use egui::Ui;

pub(super) fn render(ui: &mut Ui, name: &mut String) {
    ui.label("Name");
    ui.add(
        egui::TextEdit::singleline(name)
            .hint_text("application-network")
            .char_limit(255),
    );
    ui.label("Driver: bridge. Docker assigns the subnet and gateway.");
}
