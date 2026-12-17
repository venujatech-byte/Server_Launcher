//! Draw and validate the new name in a container rename review.

use super::lifecycle_backend::valid_name;
use egui::{TextEdit, Ui};

pub(super) fn render(ui: &mut Ui, name: &mut String, current_name: &str) -> bool {
    ui.add(crate::docker::ui_kit::text_input(
        ui,
        TextEdit::singleline(name),
        "New container name",
    ));
    valid_name(name) && name != current_name
}
