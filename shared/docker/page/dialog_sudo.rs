//! Draw the Docker sudo prompt and zeroize the password editor on dismissal.

use super::{dialog, dialog_style, focus_button, primary, Connection, DockerPage, Secret, SshRemoteHost, Ui, Zeroize};

impl DockerPage {
    pub(super) fn sudo_dialog(&mut self, ui: &Ui, selected: &str, host: Option<&SshRemoteHost>) {
        let Some(Connection::SudoPassword(message)) = &self.connection else {
            return;
        };
        let mut submit = false;
        let mut cancel = false;
        let width = 340.0_f32.min((ui.ctx().screen_rect().width() - 56.0).max(200.0));
        dialog(ui.ctx(), "docker-sudo-compact", "Docker sudo password")
            .title_bar(false)
            .default_size(egui::vec2(width, 0.0))
            .min_width(width).max_width(width)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ui.ctx(), |ui| {
                dialog_style(ui);
                ui.set_width(width);
                let palette = super::theme(ui);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(crate::lucide::SHIELD).size(15.0).color(palette.accent));
                    ui.label(egui::RichText::new("Docker sudo password").size(14.0).strong().color(palette.text_primary));
                });
                ui.label(egui::RichText::new(host.map_or("This PC", |host| &host.name)).color(palette.text_muted));
                ui.label(message);
                let password = ui.add(
                    crate::docker::ui_kit::text_input(ui, egui::TextEdit::singleline(&mut *self.sudo_input).password(true), "Sudo password")
                        .desired_width(ui.available_width()),
                );
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), password.id) {
                    state.clear_undoer();
                    state.store(ui.ctx(), password.id);
                }
                let valid = !self.sudo_input.is_empty()
                    && !self.sudo_input.contains(['\n', '\r', '\0']);
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 32.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                    submit = ui.add_enabled(valid, focus_button(primary(ui, "Continue")))
                        .on_disabled_hover_text("Enter a single-line sudo password.")
                        .clicked()
                        || (valid && password.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)));
                    cancel = ui.button("Cancel").clicked();
                });
            });
        if cancel || ui.ctx().input(|input| input.key_pressed(egui::Key::Escape)) {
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


#[cfg(test)]
#[test]
fn sudo_password_dialog_keeps_its_content_height() {
    let ctx = egui::Context::default();
    let mut page = DockerPage {
        connection: Some(Connection::SudoPassword("Enter the sudo password for this PC.".into())),
        sudo_prompt: true,
        ..Default::default()
    };
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 640.0));
    for _ in 0..3 {
        let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
            super::set_theme(ctx, &crate::theme::ThemeMode::Light.palette());
            egui::CentralPanel::default().show(ctx, |ui| page.sudo_dialog(ui, "local", None));
        });
    }
    let rect = ctx.memory(|memory| memory.area_rect(egui::Id::new("docker-sudo-compact"))).unwrap();
    assert!(rect.height() < 260.0, "Docker sudo dialog expanded to {:?}", rect);
    assert!(screen.contains_rect(rect));
}
