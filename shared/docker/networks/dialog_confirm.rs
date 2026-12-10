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
                        ui.label("Name");
                        ui.add(
                            egui::TextEdit::singleline(name)
                                .hint_text("application-network")
                                .char_limit(255),
                        );
                        ui.label("Driver: bridge. Docker assigns the subnet and gateway.");
                        true
                    }
                    Action::Remove { network } => {
                        ui.label(RichText::new(&network.name).strong());
                        ui.colored_label(
                            page::theme(ui).warning,
                            "Removing this network deletes its configuration.",
                        );
                        true
                    }
                    Action::Connect { network, container } => {
                        ui.label(RichText::new(&network.name).strong());
                        let candidates = self
                            .inventory
                            .as_ref()
                            .and_then(|inventory| inventory.containers.as_ref().ok());
                        let live = candidates.map_or(&[][..], Vec::as_slice);
                        let attached = attachments(network, live);
                        let attached_ids =
                            attached.iter().map(|row| row.id).collect::<HashSet<_>>();
                        egui::ComboBox::from_id_salt("network-connect-container")
                            .selected_text(
                                container
                                    .as_ref()
                                    .map_or("Select a container", |(_, name)| name.as_str()),
                            )
                            .show_ui(ui, |ui| {
                                for row in live.iter().filter(|row| {
                                    row.supports_connect()
                                        && !attached_ids.contains(row.id.as_str())
                                }) {
                                    let name = row.name.trim_start_matches('/');
                                    ui.selectable_value(
                                        container,
                                        Some((row.id.clone(), name.into())),
                                        format!("{name} · {}", row.state),
                                    );
                                }
                            });
                        container.is_some()
                    }
                    Action::Disconnect {
                        network,
                        container: (_, name),
                    } => {
                        ui.label(RichText::new(format!("{name} · {}", network.name)).strong());
                        ui.colored_label(
                            page::theme(ui).warning,
                            "Disconnecting can interrupt traffic to this container.",
                        );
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
