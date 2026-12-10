//! Draws the selected network action and its confirmation controls.

use super::*;

impl Networks {
    pub(super) fn confirm(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        blocked: bool,
    ) {
        let Some(form) = &mut self.form else { return };
        let title = form.title();
        let mut close = false;
        let mut submitted = None;
        page::dialog(ui.ctx(), "docker-network-confirm", title)
            .show(ui.ctx(), |ui| {
                page::dialog_style(ui);
                ui.label(engine_name);
                let ready = match form {
                    Action::Create { name } => {
                        dialog_create::render(ui, name);
                        true
                    }
                    Action::Remove { network } => {
                        dialog_remove::render(ui, &network.name);
                        true
                    }
                    Action::Connect { network, container } => {
                        let candidates = self
                            .inventory
                            .as_ref()
                            .and_then(|inventory| inventory.containers.as_ref().ok());
                        dialog_connect::render(ui, network, container, candidates.map_or(&[], Vec::as_slice))
                    }
                    Action::Disconnect { network, container: (_, name) } => {
                        dialog_disconnect::render(ui, &network.name, name);
                        true
                    }
                };
                if let Some(error) = &self.form_error {
                    ui.colored_label(page::theme(ui).danger, error);
                }
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                    if ui
                        .add_enabled(ready && !blocked, if matches!(form, Action::Create { .. }) {
                            page::primary(ui, title)
                        } else {
                            egui::Button::new(title)
                        })
                        .on_disabled_hover_text(
                            "Select an eligible container and wait for the engine connection.",
                        )
                        .clicked()
                    {
                        match super::actions::submit(engine, queue, form) {
                            Ok(job) => {
                                submitted = Some(job);
                                close = true;
                            }
                            Err(error) => self.form_error = Some(error),
                        }
                    }
                });
            });
        if let Some(job) = submitted {
            self.records.push(Record {
                job,
                prior: JobState::Queued,
            });
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        if close {
            self.close_form();
        }
    }
}
