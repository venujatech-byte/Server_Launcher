//! Draw and resolve the Docker service restart confirmation.

use super::{header::target_label, *};

impl DockerPage {
    pub(super) fn restart_dialog(
        &mut self, ui: &mut Ui, host: Option<&SshRemoteHost>, supports_service: bool,
    ) -> bool {
        let p = theme(ui);
        if !self.restart_confirm {
            return false;
        }
        let mut restart = false;
        let mut cancel = false;
        let title = "Restart Docker";
        dialog(ui.ctx(), "docker-restart-service", title)
            .title_bar(false)
            .default_height(0.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .frame(Frame::window(&ui.ctx().style()).fill(p.bg_card).rounding(12.0).inner_margin(12.0))
            .show(ui.ctx(), |ui| {
                match_widgets(ui);
                ui.set_width(widgets::form_width(ui.ctx(), 320.0));
                ui.horizontal(|ui| {
                    ui.colored_label(p.warning, crate::lucide::REFRESH_CW);
                    ui.label(RichText::new(title).heading().strong());
                });
                ui.label("Restarting the Docker service may interrupt running containers on this machine.");
                let target = host.map(target_label).unwrap_or_else(|| "This PC".to_owned());
                code(ui, &format!("{target}\nsystemctl restart docker.service"));
                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    restart = ui.add_enabled(supports_service, focus_button(primary(ui, "Restart Docker").rounding(6.0)))
                        .on_disabled_hover_text("Requires the system Docker service on a Linux host.")
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
                cancel |= ui.input(|input| input.key_pressed(egui::Key::Escape));
            });
        self.restart_confirm = !(cancel || restart);
        restart
    }
}
