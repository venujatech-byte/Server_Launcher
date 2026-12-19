//! Draw the Docker sudo prompt and zeroize the password editor on dismissal.

use super::{dialog, dialog_style, focus_button, primary, Connection, DockerPage, Secret, SshRemoteHost, Ui, Zeroize};

impl DockerPage {
    pub(super) fn sudo_dialog(&mut self, ui: &Ui, selected: &str, host: Option<&SshRemoteHost>) {
        let Some(Connection::SudoPassword(message)) = &self.connection else {
            return;
        };
        #[cfg(target_os = "linux")]
        if selected == "local" {
            let palette = super::theme(ui);
            let mut grant = false;
            let mut cancel = false;
            let id = egui::Id::new("local-docker-permission");
            crate::modals::modal_backdrop(ui.ctx(), id);
            egui::Window::new("Docker permissions").id(id).title_bar(false)
                .order(egui::Order::Foreground).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .resizable(false).collapsible(false)
                .frame(egui::Frame::none().fill(palette.bg_card).rounding(14.0).inner_margin(14.0))
                .show(ui.ctx(), |ui| {
                    use crate::remote_desktop::ui_kit as kit;
                    kit::apply_text_styles(ui);
                    ui.set_width(310.0_f32.min((ui.ctx().screen_rect().width() - 56.0).max(160.0)));
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(crate::lucide::SHIELD).color(palette.accent));
                        ui.label(egui::RichText::new("Docker permissions").size(14.0).strong());
                    });
                    ui.label("Docker on This PC needs administrator authorization. Your system will ask for approval.");
                    if message.contains("canceled") { ui.colored_label(palette.warning, message); }
                    if !std::path::Path::new("/usr/share/polkit-1/actions/com.serverlauncher.docker.policy").is_file() {
                        ui.label(egui::RichText::new("The RPM or DEB includes a policy that lets the system retain authorization. Without it, the system may ask again.").size(11.0).color(palette.text_muted));
                    }
                    ui.add_space(5.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        grant = ui.add(egui::Button::new(egui::RichText::new("Grant sudo").color(palette.accent_text))
                            .fill(palette.accent).stroke(egui::Stroke::NONE).rounding(9.0).min_size(egui::vec2(90.0, 29.0))).clicked();
                        cancel = kit::secondary_button(ui, "Don't grant", &palette).clicked();
                    });
                });
            if cancel || ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
                self.sudo_prompt = false;
                self.sudo_input.zeroize();
            } else if grant {
                self.local_polkit = true;
                self.refresh(ui, selected, host);
            }
            return;
        }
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
