//! Draws registry authentication fields and clears the password editor undo state.

use crate::docker::ui_kit::{form_label, form_section, form_text};
use egui::{TextEdit, Ui};
use zeroize::Zeroizing;

pub(super) fn render(
    ui: &mut Ui,
    destination: &str,
    input: &mut String,
    secret: &mut Zeroizing<String>,
) {
    super::dialog_push::render(ui, destination);
    form_section(ui, |ui| {
        form_label(ui, "Username");
        form_text(ui, input, "");
        form_label(ui, "Password or access token");
        let mut edit = crate::docker::ui_kit::text_input(
            ui,
            TextEdit::singleline(&mut **secret).password(true),
            "",
        )
        .char_limit(480)
        .desired_width(f32::INFINITY)
        .show(ui);
        edit.state.clear_undoer();
        edit.state.store(ui.ctx(), edit.response.id);
        form_label(
            ui,
            "Docker saves the login using the credential settings on this machine.",
        );
    });
}
