//! Draws the selected volume action and its confirmation controls.

use super::*;
use crate::docker::ui_kit::resource_dialog;

const WAIT: &str = "Wait for the engine connection and any volume job to finish.";

impl Volumes {
    pub(super) fn removal_blocker(&self, blocked: bool) -> Option<&'static str> {
        let inspection = self.inspected.as_ref().and_then(|result| result.as_ref().ok());
        match inspection {
            _ if blocked => Some(WAIT),
            None => Some("Inspect the volume before removing it."),
            _ if self.inspecting.is_some() || self.list_error.is_some() =>
                Some("Verify volume details and attachments before removing it."),
            Some(entry) if !entry.attachments.is_empty() =>
                Some("Attached containers must be removed before the volume can be removed."),
            Some(entry) if matches!(&self.form, Some(Form::Remove(expected))
                if !actions::same_identity(&entry.volume, expected)) =>
                Some("This volume changed. Close this dialog and review the new volume."),
            _ => None,
        }
    }

    pub(super) fn confirm(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        blocked: bool,
    ) {
        let reason = match self.form {
            None => return,
            Some(Form::Create(_)) => blocked.then_some(WAIT),
            Some(Form::Remove(_)) => self.removal_blocker(blocked),
        };
        let Some(form) = &mut self.form else { return };
        let create = matches!(form, Form::Create(_));
        let (id, title) = if create {
            ("docker-volume-create", "Create volume")
        } else {
            ("docker-volume-confirm", "Remove Volume")
        };
        let (mut close, submit) = resource_dialog(
            ui, id, title, engine_name, create, self.form_error.as_deref(),
            reason.unwrap_or_default(),
            |ui| {
                match form {
                    Form::Create(name) => dialog_create::render(ui, name),
                    Form::Remove(volume) => dialog_remove::render(ui, &volume.name),
                }
                reason.is_none()
            },
        );
        if submit {
            close |= self.records.record(super::actions::submit(engine, queue, form), &mut self.form_error);
        }
        if close {
            self.close_form();
        }
    }
}
