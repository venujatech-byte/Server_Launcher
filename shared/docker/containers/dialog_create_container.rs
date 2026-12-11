//! Configure a stopped container without scrolling the dialog itself.

use super::create_backend::{Create, Mount, Port, Restart};
use crate::docker::{
    jobs::{Job, JobQueue, JobState},
    page,
    ui_kit::{
        chip, detail_card, form_dialog, form_header, form_section, form_segments, form_width,
        requests::Read, text_input,
    },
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
        if let Some(result) = Read::poll(&mut self.image_request) {
            self.images = Some(result);
        }
        let viewport = ui.ctx().screen_rect().size();
        const WIDTH: f32 = 560.0;
        let width = form_width(ui.ctx(), WIDTH);
        let short = viewport.y < 575.0 || width < 445.0;
        let mut close = false;
        let mut submitted = None;
        form_dialog(ui.ctx(), "docker-create", "New container", WIDTH).show(ui.ctx(), |ui| {
            close = form_header(ui, "New container", engine_name, true);
            ui.spacing_mut().item_spacing.y = 4.0;
            let p = page::theme(ui);
            ui.colored_label(
                p.text_muted,
                "Creates a stopped container from an image on this engine.",
            );
            if short {
                ui.horizontal_wrapped(|ui| {
                    for (section, label) in [(0, "Container"), (1, "Bindings"), (2, "Resources")] {
                        page::detail_tab(ui, &mut self.section, section, label);
                    }
                });
            }
            if !short || self.section == 0 {
                self.identity(ui, engine, stale);
            }
            if !short || self.section == 1 {
                self.published_ports(ui);
                self.bind_mounts(ui);
            }
            if !short || self.section == 0 {
                self.environment_editor(ui);
            }
            if !short || self.section == 2 {
                self.resources(ui);
            }
            if let Some(error) = &self.error {
                ui.colored_label(p.danger, error);
            }
            if stale {
                ui.colored_label(
                    p.warning,
                    "Wait for the engine connection before creating a container.",
                );
            }
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    if ui
                        .add_enabled(
                            !stale,
                            page::focus_button(page::primary(ui, "Create container")),
                        )
                        .clicked()
                    {
                        let windows_local = cfg!(windows) && matches!(engine, Engine::Local(_));
                        match self.flags(windows_local).and_then(|(args, environment)| {
                            queue
                                .submit_create(engine, args, environment)
                                .map_err(|error| error.to_string())
                        }) {
                            Ok(job) => {
                                submitted = Some(job);
                                close = true;
                            }
                            Err(error) => self.error = Some(error),
                        }
                    }
                    close |= ui
                        .add(page::focus_button(egui::Button::new("Cancel")))
                        .clicked();
                    if ui.available_width() > 235.0 {
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.colored_label(
                                p.text_muted,
                                "Start it from Containers after creation.",
                            );
                        });
                    }
                },
            );
        });
        if close {
            *self = Self::default();
        }
        submitted
    }

    fn identity(&mut self, ui: &mut Ui, engine: &Engine, stale: bool) {
        let p = page::theme(ui);
        form_section(ui, |ui| {
            ui.columns(2, |columns| {
                let image = &mut columns[0];
                image.colored_label(p.text_muted, "Image");
                if let Some(label) = &self.image_label {
                    image
                        .add(egui::Label::new(RichText::new(label).monospace()).truncate())
                        .on_hover_text(&self.image);
                } else {
                    image.horizontal(|ui| {
                        let picker_width = 2.0 * ui.spacing().button_padding.x
                            + ui.spacing().icon_width
                            + ui.spacing().icon_spacing;
                        let width =
                            (ui.available_width() - picker_width - ui.spacing().item_spacing.x)
                                .max(0.0);
                        ui.add_sized(
                            [width, ui.spacing().interact_size.y],
                            text_input(
                                ui,
                                egui::TextEdit::singleline(&mut self.image)
                                    .font(egui::TextStyle::Monospace),
                                "nginx:latest",
                            )
                            .desired_width(f32::INFINITY),
                        );
                        egui::ComboBox::from_id_salt("create-installed-images")
                            .width(picker_width)
                            .selected_text("")
                            .show_ui(ui, |ui| {
                                if self.images.is_none() && self.image_request.is_none() && !stale {
                                    self.image_request =
                                        Some(Read::start(ui, engine, |engine, cancel| {
                                            let output = engine.read_with_cancel(
                                                "image",
                                                &["ls", "--format", "{{.Repository}}:{{.Tag}}"],
                                                Some(cancel),
                                            )?;
                                            let mut refs = output
                                                .lines()
                                                .filter(|name| {
                                                    !name.is_empty() && !name.contains("<none>")
                                                })
                                                .map(str::to_owned)
                                                .collect::<Vec<_>>();
                                            refs.sort_unstable();
                                            refs.dedup();
                                            Ok(refs)
                                        }));
                                }
                                match &self.images {
                                    Some(Ok(images)) if !images.is_empty() => {
                                        for image in images {
                                            ui.selectable_value(
                                                &mut self.image,
                                                image.clone(),
                                                image,
                                            );
                                        }
                                    }
                                    Some(Ok(_)) => {
                                        ui.label("No tagged images on this engine.");
                                    }
                                    Some(Err(error)) => {
                                        ui.label("Could not list images. Enter a reference.")
                                            .on_hover_text(error);
                                        if ui.button("Retry").clicked() {
                                            self.images = None;
                                        }
                                    }
                                    None => {
                                        ui.label(if stale {
                                            "Waiting for the engine."
                                        } else {
                                            "Loading images…"
                                        });
                                    }
                                }
                            });
                    });
                }
                field(&mut columns[1], "Name", "my-container", &mut self.name);
            })
        });
    }

    fn published_ports(&mut self, ui: &mut Ui) {
        let p = page::theme(ui);
        form_section(ui, |ui| {
            if binding_header(
                ui,
                "Published ports",
                "Add port",
                self.ports.len(),
                &mut self.port_index,
            ) {
                self.port_index = self.ports.len();
                self.ports.push(Port::new());
            }
            let Some(port) = self.ports.get_mut(self.port_index) else {
                ui.colored_label(p.text_muted, "No published ports.");
                return;
            };
            let mut remove = false;
            ui.push_id(("port", self.port_index), |ui| {
                if ui.available_width() >= 520.0 {
                    ui.columns(4, |columns| {
                        field(&mut columns[0], "Host IP", "127.0.0.1", &mut port.bind);
                        field(&mut columns[1], "Host port", "8080", &mut port.host);
                        field(&mut columns[2], "Container port", "80", &mut port.container);
                        columns[3].colored_label(p.text_muted, "Protocol");
                        remove = port_controls(&mut columns[3], port);
                    });
                } else {
                    ui.columns(3, |columns| {
                        field(&mut columns[0], "Host IP", "127.0.0.1", &mut port.bind);
                        field(&mut columns[1], "Host port", "8080", &mut port.host);
                        field(&mut columns[2], "Container port", "80", &mut port.container);
                    });
                    remove = port_controls(ui, port);
                }
                if let Ok(address) = port.address() {
                    ui.horizontal_wrapped(|ui| {
                        if address.is_loopback() {
                            chip(ui, "Local only", p.success);
                            ui.colored_label(
                                p.text_muted,
                                "Only the Docker host can reach this binding.",
                            );
                        } else {
                            chip(ui, "Public", p.warning);
                            ui.colored_label(
                                p.warning,
                                "Published ports can bypass host firewall rules.",
                            );
                        }
                    });
                }
            });
            if remove {
                self.ports.remove(self.port_index);
                self.port_index = self.port_index.min(self.ports.len().saturating_sub(1));
            }
        });
    }

    fn bind_mounts(&mut self, ui: &mut Ui) {
        let p = page::theme(ui);
        form_section(ui, |ui| {
            if binding_header(
                ui,
                "Bind mounts",
                "Add mount",
                self.mounts.len(),
                &mut self.mount_index,
            ) {
                self.mount_index = self.mounts.len();
                self.mounts.push(Mount::default());
            }
            let Some(mount) = self.mounts.get_mut(self.mount_index) else {
                detail_card(ui, |ui| {
                    ui.colored_label(p.text_muted, "No bind mounts. Files in the container’s writable layer are lost when it is removed.");
                });
                return;
            };
            let mut remove = false;
            ui.push_id(("mount", self.mount_index), |ui| {
                ui.columns(2, |columns| {
                    field(
                        &mut columns[0],
                        "Engine-host path",
                        "/srv/data",
                        &mut mount.source,
                    );
                    field(
                        &mut columns[1],
                        "Container path",
                        "/data",
                        &mut mount.destination,
                    );
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut mount.read_only, "Read-only");
                    remove = ui
                        .button(crate::lucide::X)
                        .on_hover_text("Remove this bind mount")
                        .clicked();
                });
            });
            if remove {
                self.mounts.remove(self.mount_index);
                self.mount_index = self.mount_index.min(self.mounts.len().saturating_sub(1));
            }
        });
    }

    fn environment_editor(&mut self, ui: &mut Ui) {
        let p = page::theme(ui);
        form_section(ui, |ui| {
            ui.strong("Environment");
            egui::ScrollArea::vertical()
                .id_salt("create-env-input")
                .max_height(44.0)
                .show(ui, |ui| {
                    let mut edit = text_input(
                        ui,
                        egui::TextEdit::multiline(&mut *self.environment).code_editor(),
                        "NAME=value",
                    )
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .show(ui);
                    edit.state.clear_undoer();
                    edit.state.store(ui.ctx(), edit.response.id);
                });
            ui.horizontal_wrapped(|ui| {
                chip(ui, "Visible", p.warning);
                ui.colored_label(
                    p.text_muted,
                    "Engine users with inspect access can read these values.",
                );
            });
        });
    }

    fn resources(&mut self, ui: &mut Ui) {
        form_section(ui, |ui| {
            ui.strong("Resources and restart");
            ui.columns(2, |columns| {
                field(
                    &mut columns[0],
                    "CPU limit (cores)",
                    "Optional",
                    &mut self.cpus,
                );
                field(
                    &mut columns[1],
                    "Memory limit (MiB)",
                    "Optional",
                    &mut self.memory_mib,
                );
            });
            ui.colored_label(page::theme(ui).text_muted, "Restart policy");
            form_segments(
                ui,
                &mut self.restart,
                &[
                    (Restart::No, "No"),
                    (Restart::OnFailure, "On failure"),
                    (Restart::Always, "Always"),
                    (Restart::UnlessStopped, "Unless stopped"),
                ],
            );
        });
    }
}

fn port_controls(ui: &mut Ui, port: &mut Port) -> bool {
    ui.horizontal_wrapped(|ui| {
        page::filter(ui, &mut port.udp, false, "tcp");
        page::filter(ui, &mut port.udp, true, "udp");
        ui.button(crate::lucide::X)
            .on_hover_text("Remove this port")
            .clicked()
    })
    .inner
}

fn binding_header(ui: &mut Ui, title: &str, add: &str, count: usize, index: &mut usize) -> bool {
    let mut add_clicked = false;
    ui.horizontal_wrapped(|ui| {
        ui.strong(title);
        if count > 1 {
            egui::ComboBox::from_id_salt(title)
                .width(54.0)
                .selected_text(format!("{} / {count}", *index + 1))
                .show_ui(ui, |ui| {
                    for item in 0..count {
                        ui.selectable_value(index, item, (item + 1).to_string());
                    }
                });
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let label = format!("{}  {add}", crate::lucide::PLUS);
            add_clicked = ui
                .add(page::focus_button(egui::Button::new(label)))
                .clicked();
        });
    });
    add_clicked
}

fn field(ui: &mut Ui, label: &str, hint: &str, value: &mut String) {
    ui.colored_label(page::theme(ui).text_muted, label);
    ui.add(text_input(ui, egui::TextEdit::singleline(value), hint).desired_width(f32::INFINITY));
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
