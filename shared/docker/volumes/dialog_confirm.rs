//! Draws the selected volume action and its confirmation controls.

use super::*;
use crate::docker::ui_kit::{form_dialog, form_header};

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
        let create = matches!(form, Form::Create(_));
        let title = if create {
            "Create volume"
        } else {
            "Remove Volume"
        };
        let mut close = false;
        let mut submitted = None;
        let window = if create {
            form_dialog(ui.ctx(), "docker-volume-create", title, 500.0)
        } else {
            page::dialog(ui.ctx(), "docker-volume-confirm", title)
        };
        window.show(ui.ctx(), |ui| {
            if create {
                close = form_header(ui, title, engine_name, true);
            } else {
                page::dialog_style(ui);
                ui.label(engine_name);
            }
            match form {
                Form::Create(name) => dialog_create::render(ui, name),
                Form::Remove(volume) => dialog_remove::render(ui, &volume.name),
            }
            if let Some(error) = &self.form_error {
                ui.colored_label(page::theme(ui).danger, error);
            }
            let layout = if create {
                egui::Layout::right_to_left(egui::Align::Center)
            } else {
                egui::Layout::left_to_right(egui::Align::Center)
            };
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                layout,
                |ui| {
                    if !create && ui.button("Cancel").clicked() {
                        close = true;
                    }
                    if ui
                        .add_enabled(
                            !blocked,
                            page::focus_button(if create {
                                page::primary(ui, title)
                            } else {
                                egui::Button::new(title)
                            }),
                        )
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
                    if create && ui.button("Cancel").clicked() {
                        close = true;
                    }
                },
            );
        });
        if let Some(job) = submitted {
            self.records.push(Record {
                job,
                prior: JobState::Queued,
            });
        }
        if close {
            self.close_form();
        }
    }
}
