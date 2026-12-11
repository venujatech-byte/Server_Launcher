//! Draw the create container form and display its job state.

use super::create_backend::{Create, Mount, Port, Restart};
use crate::docker::{
    jobs::{Job, JobQueue, JobState},
    Engine,
};
use egui::{RichText, Ui};

impl Create {
    pub fn render(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        stale: bool,
    ) -> Option<Job> {
        if !self.open {
            return None;
        }
        let mut close = false;
        let mut submitted = None;
        crate::docker::page::dialog(ui.ctx(), "docker-create", "New Container")
            .default_width(450.0)
            .max_height(ui.ctx().screen_rect().height() * 0.85)
            .show(ui.ctx(), |ui| {
                crate::docker::page::dialog_style(ui);
                ui.label(RichText::new(engine_name).color(crate::docker::page::theme(ui).text_muted));
                ui.label("Creates a stopped container from an image already on this engine.");
                egui::ScrollArea::vertical()
                    .max_height((ui.ctx().screen_rect().height() * 0.60).max(140.0))
                    .show(ui, |ui| {
                        if let Some(label) = &self.image_label {
                            ui.label(format!("Selected image: {label}"));
                            ui.label(
                                RichText::new(&self.image)
                                    .monospace()
                                    .color(crate::docker::page::theme(ui).text_muted),
                            );
                        } else {
                            field(ui, "Image", "nginx:latest", &mut self.image);
                        }
                        field(ui, "Name", "my-container", &mut self.name);
                        ui.add_space(7.0);
                        ui.label(RichText::new("Published ports").strong());
                        let mut remove = None;
                        for (index, port) in self.ports.iter_mut().enumerate() {
                            ui.push_id(("port", index), |ui| {
                                field(ui, "Bind address", "127.0.0.1", &mut port.bind);
                                field(ui, "Host port", "8080", &mut port.host);
                                field(ui, "Container port", "80", &mut port.container);
                                ui.checkbox(&mut port.udp, "UDP");
                                if port.address().is_ok_and(|address| !address.is_loopback()) {
                                    ui.colored_label(
                                        crate::docker::page::theme(ui).warning,
                                        "Public · Published ports can bypass host firewall rules.",
                                    );
                                }
                                if ui.button("Remove port").clicked() {
                                    remove = Some(index);
                                }
                            });
                        }
                        if let Some(index) = remove {
                            self.ports.remove(index);
                        }
                        if ui.button("Add port").clicked() {
                            self.ports.push(Port::new());
                        }

                        ui.add_space(7.0);
                        ui.label(RichText::new("Bind mounts").strong());
                        let mut remove = None;
                        for (index, mount) in self.mounts.iter_mut().enumerate() {
                            ui.push_id(("mount", index), |ui| {
                                field(ui, "Engine-host path", "/srv/data", &mut mount.source);
                                field(ui, "Container path", "/data", &mut mount.destination);
                                ui.checkbox(&mut mount.read_only, "Read-only");
                                if ui.button("Remove mount").clicked() {
                                    remove = Some(index);
                                }
                            });
                        }
                        if let Some(index) = remove {
                            self.mounts.remove(index);
                        }
                        if ui.button("Add mount").clicked() {
                            self.mounts.push(Mount::default());
                        }

                        ui.add_space(7.0);
                        ui.label(RichText::new("Environment").strong());
                        let mut edit = egui::TextEdit::multiline(&mut *self.environment)
                            .hint_text("NAME=value")
                            .desired_rows(3)
                            .show(ui);
                        edit.state.clear_undoer();
                        edit.state.store(ui.ctx(), edit.response.id);
                        ui.label(
                            RichText::new(
                                "Engine users with inspect access can read these values.",
                            )
                            .color(crate::docker::page::theme(ui).text_muted),
                        );
                        field(ui, "CPU limit", "Optional", &mut self.cpus);
                        field(ui, "Memory limit (MiB)", "Optional", &mut self.memory_mib);
                        ui.horizontal(|ui| {
                            ui.label("Restart policy");
                            egui::ComboBox::from_id_salt("restart-policy")
                                .selected_text(self.restart.cli())
                                .show_ui(ui, |ui| {
                                    for policy in [
                                        Restart::No,
                                        Restart::OnFailure,
                                        Restart::Always,
                                        Restart::UnlessStopped,
                                    ] {
                                        ui.selectable_value(
                                            &mut self.restart,
                                            policy,
                                            policy.cli(),
                                        );
                                    }
                                });
                        });
                    });
                if let Some(error) = &self.error {
                    ui.colored_label(crate::docker::page::theme(ui).danger, error);
                }
                if stale {
                    ui.colored_label(
                        crate::docker::page::theme(ui).warning,
                        "Wait for the engine connection before creating a container.",
                    );
                }
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                    if ui
                        .add_enabled(!stale, crate::docker::page::focus_button(crate::docker::page::primary(ui, "Create container")))
                        .clicked()
                    {
                        let windows_local = cfg!(windows) && matches!(engine, Engine::Local(_));
                        match self.flags(windows_local).and_then(|(args, environment)| {
                            queue.submit_create(engine, args, environment).map_err(|error| error.to_string())
                        }) {
                            Ok(job) => {
                                submitted = Some(job);
                                close = true;
                            }
                            Err(error) => self.error = Some(error),
                        }
                    }
                });
            });
        if close {
            *self = Self::default();
        }
        submitted
    }
}

fn field(ui: &mut Ui, label: &str, hint: &str, value: &mut String) {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        ui.add(egui::TextEdit::singleline(value).hint_text(hint));
    });
}

pub fn job_message(state: JobState) -> &'static str {
    match state {
        JobState::Queued => "Container creation queued.",
        JobState::Running => "Creating container…",
        JobState::Succeeded => "Container created.",
        JobState::Failed => {
            "Container creation failed. Check the image and settings on this engine."
        }
        JobState::Canceled => "Container creation canceled.",
        JobState::Unknown => "Creation outcome unknown. Check the container list before retrying.",
    }
}
