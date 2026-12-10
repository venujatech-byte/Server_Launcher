//! Draws the selected volume action and its confirmation controls.

use super::*;

impl Volumes {
    pub(super) fn confirm(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        blocked: bool,
    ) {
        let Some(form) = &mut self.form else { return };
        let title = if matches!(form, Form::Create(_)) {
            "Create Volume"
        } else {
            "Remove Volume"
        };
        let mut close = false;
        let mut submitted = None;
        page::dialog(ui.ctx(), "docker-volume-confirm", title)
            .show(ui.ctx(), |ui| {
                page::dialog_style(ui);
                ui.label(engine_name);
                match form {
                    Form::Create(name) => {
                        ui.label("Name");
                        ui.add(
                            egui::TextEdit::singleline(name)
                                .hint_text("application-data")
                                .char_limit(255),
                        );
                        ui.label("Driver: local");
                    }
                    Form::Remove(volume) => {
                        ui.label(RichText::new(&volume.name).strong());
                        ui.colored_label(
                            page::theme(ui).warning,
                            "Removing this volume permanently deletes its data.",
                        );
                        ui.label("Docker will recheck that no containers are attached.");
                    }
                }
                if let Some(error) = &self.form_error {
                    ui.colored_label(page::theme(ui).danger, error);
                }
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                    if ui
                        .add_enabled(!blocked, if matches!(form, Form::Create(_)) {
                            page::primary(ui, title)
                        } else {
                            egui::Button::new(title)
                        })
                        .on_disabled_hover_text(
                            "Wait for the engine connection and any volume job to finish.",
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
