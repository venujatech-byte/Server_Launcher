//! Draws the selected volume action and its confirmation controls.

use super::*;
use crate::docker::ui_kit::resource_dialog;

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
        let id = if create { "docker-volume-create" } else { "docker-volume-confirm" };
        let (mut close, submit) = resource_dialog(
            ui, id, title, engine_name, create, self.form_error.as_deref(),
            "Wait for the engine connection and any volume job to finish.",
            |ui| {
                match form {
                    Form::Create(name) => dialog_create::render(ui, name),
                    Form::Remove(volume) => dialog_remove::render(ui, &volume.name),
                }
                !blocked
            },
        );
        if submit {
            match super::actions::submit(engine, queue, form) {
                Ok(job) => {
                    self.records.push(job);
                    close = true;
                }
                Err(error) => self.form_error = Some(error),
            }
        }
        if close {
            self.close_form();
        }
    }
}
