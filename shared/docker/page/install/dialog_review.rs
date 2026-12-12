//! Review commands and collect approval for the selected Docker installation.

use super::*;

impl Installer {
    pub(super) fn review_plan(
        &mut self,
        ui: &Ui,
        binding: &str,
        host: Option<&SshRemoteHost>,
        target: Target,
    ) {
        let name = host.map_or("This PC", |host| host.name.as_str());
        if let Some(Ok(facts)) = &self.facts {
            if let Ok(plan) = Plan::build(facts, self.mode, host.is_some()) {
                let mut approve = false;
                let mut cancel = false;
                dialog(
                    ui.ctx(),
                    "docker-install-review",
                    "Review Docker setup",
                )
                .default_width((ui.ctx().screen_rect().width() - 48.0).clamp(225.0, 640.0))
                .show(ui.ctx(), |ui| {
                    dialog_style(ui);
                    ui.strong(name);
                    ui.label(plan.method);
                    ui.colored_label(theme(ui).text_muted, plan.note);
                    if facts.windows && host.is_some() {
                        ui.colored_label(theme(ui).text_muted, "Docker management over SSH requires a Linux host with a Unix socket.");
                    }
                    if plan.accepts_password() {
                        let mut edit = crate::docker::ui_kit::text_input(ui, egui::TextEdit::singleline(&mut *self.password).password(true), "Sudo password (if required)")
                            .show(ui);
                        edit.state.clear_undoer();
                        edit.state.store(ui.ctx(), edit.response.id);
                    }
                    egui::ScrollArea::vertical()
                        .max_height((ui.ctx().screen_rect().height() * 0.5).max(120.0))
                        .show(ui, |ui| {
                            for (index, (title, command)) in
                                plan.commands(!self.password.is_empty()).enumerate()
                            {
                                ui.strong(format!("{}. {title}", index + 1));
                                crate::docker::page::code(ui, &command);
                            }
                        });
                    ui.horizontal(|ui| {
                        cancel = ui.button("Cancel").clicked();
                        approve = ui
                            .add(focus_button(primary(ui, "Approve and run")))
                            .clicked();
                    });
                });
                if approve {
                    if let Some(Ok(facts)) = self.facts.take() {
                        let password = std::mem::take(&mut self.password);
                        self.run = Some(start_install(
                            ui, binding, name, target, facts, plan, password,
                        ));
                    }
                    self.close_review();
                } else if cancel {
                    self.close_review();
                }
            }
        }
    }
}
