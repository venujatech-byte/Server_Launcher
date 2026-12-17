//! Draw the Docker sudo prompt and zeroize the password editor on dismissal.

use super::{dialog, dialog_style, focus_button, primary, Connection, DockerPage, Secret, SshRemoteHost, Ui, Zeroize};

impl DockerPage {
    pub(super) fn sudo_dialog(&mut self, ui: &Ui, selected: &str, host: Option<&SshRemoteHost>) {
        let Some(Connection::SudoPassword(message)) = &self.connection else {
            return;
        };
        let mut submit = false;
        let mut cancel = false;
        dialog(ui.ctx(), "docker-sudo", "Docker sudo password")
            .default_width(390.0)
            .show(ui.ctx(), |ui| {
                dialog_style(ui);
                ui.strong(host.map_or("This PC", |host| &host.name));
                ui.label(message);
                let password = ui.add(
                    crate::docker::ui_kit::text_input(ui, egui::TextEdit::singleline(&mut *self.sudo_input).password(true), "Sudo password")
                        .desired_width(360.0),
                );
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), password.id) {
                    state.clear_undoer();
                    state.store(ui.ctx(), password.id);
                }
                let valid = !self.sudo_input.is_empty()
                    && !self.sudo_input.contains(['\n', '\r', '\0']);
                ui.horizontal(|ui| {
                    cancel = ui.button("Cancel").clicked();
                    submit = ui.add_enabled(valid, focus_button(primary(ui, "Continue")))
                        .on_disabled_hover_text("Enter a single-line sudo password.")
                        .clicked()
                        || (valid && password.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)));
                });
            });
        if cancel {
            self.sudo_input.zeroize();
            self.sudo_prompt = false;
        } else if submit {
            if let Some(secret) = Secret::new(std::mem::take(&mut self.sudo_input)) {
                self.sudo_passwords.insert(self.target.clone(), secret);
                self.refresh(ui, selected, host);
            }
        }
    }
}
