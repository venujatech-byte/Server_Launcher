//! Draws the selected network action and its confirmation controls.

use super::*;
use crate::docker::ui_kit::{form_dialog, form_header, resource_footer};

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
        let mut close = false;
        let mut submitted = None;
        let window = if create {
            form_dialog(ui.ctx(), "docker-network-create", title, 500.0)
        } else {
            page::dialog(ui.ctx(), "docker-network-confirm", title)
        };
        window.show(ui.ctx(), |ui| {
            if create {
                close = form_header(ui, title, engine_name, true);
            } else {
                page::dialog_style(ui);
                ui.label(engine_name);
            }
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
            if let Some(error) = &self.form_error {
                ui.colored_label(page::theme(ui).danger, error);
            }
            if resource_footer(
                ui, title, create, ready && !blocked, &mut close,
                "Select an eligible container and wait for the engine connection.",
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
