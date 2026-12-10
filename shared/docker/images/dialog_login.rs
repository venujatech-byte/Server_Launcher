//! Draws registry authentication fields and clears the password editor undo state.

use crate::docker::page;
use egui::{RichText, TextEdit, Ui};
use zeroize::Zeroizing;

pub(super) fn render(ui: &mut Ui, destination: &str, input: &mut String, secret: &mut Zeroizing<String>) {
    super::dialog_push::render(ui, destination);
    ui.label("Username");
    ui.add(TextEdit::singleline(input));
    ui.label("Password or access token");
    let mut edit = TextEdit::singleline(&mut **secret).password(true).char_limit(480).show(ui);
    edit.state.clear_undoer();
    ui.label(RichText::new("Docker saves the login using the credential settings on this machine.")
        .color(page::theme(ui).text_muted));
}
