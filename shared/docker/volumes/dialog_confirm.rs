//! Draws the selected volume action and its confirmation controls.

use super::*;
use crate::docker::ui_kit::{form_dialog, form_header, resource_footer};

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
            if resource_footer(
                ui, title, create, !blocked, &mut close,
                "Wait for the engine connection and any volume job to finish.",
            ) {
                match super::actions::submit(engine, queue, form) {
                    Ok(job) => {
                        submitted = Some(job);
                        close = true;
                    }
                    Err(error) => self.form_error = Some(error),
                }
            }
        });
        if let Some(job) = submitted {
            self.records.push(job);
        }
        if close {
            self.close_form();
        }
    }
}
