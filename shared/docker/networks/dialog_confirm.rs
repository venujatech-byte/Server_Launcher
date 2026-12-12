//! Draws the selected network action and its confirmation controls.

use super::*;
use crate::docker::ui_kit::resource_dialog;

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
        let create = matches!(form, Action::Create { .. });
        let title = if create {
            "Create network"
        } else {
            form.title()
        };
        let id = if create { "docker-network-create" } else { "docker-network-confirm" };
        let (mut close, submit) = resource_dialog(
            ui, id, title, engine_name, create, self.form_error.as_deref(),
            "Select an eligible container and wait for the engine connection.",
            |ui| {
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
                        dialog_connect::render(
                            ui,
                            network,
                            container,
                            candidates.map_or(&[], Vec::as_slice),
                        )
                    }
                    Action::Disconnect {
                        network,
                        container: (_, name),
                    } => {
                        dialog_disconnect::render(ui, &network.name, name);
                        true
                    }
                };
                ready && !blocked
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
