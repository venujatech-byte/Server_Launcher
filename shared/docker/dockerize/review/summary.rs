//! Show the deployment summary and review actions.

use super::*;
use super::form::{field_label, section};

impl ProjectReview {
    pub(super) fn is_stack(&self) -> bool {
        self.profile.is_some_and(|p| p.setup == Setup::Stack)
    }

    pub(super) fn summary(
        &mut self,
        ui: &mut Ui,
        hosts: &[SshRemoteHost],
        docker: &mut DockerPage,
        recipe: &Result<Recipe, String>,
    ) {
        let p = page::theme(ui);
        section(ui, p.bg_card, |ui| {
            if self.is_stack() {
                ui.heading("Compose project");
                let file = self.facts.as_ref().and_then(|f| f.manifests.compose_file());
                ui.label(file.unwrap_or("Select a Compose file in the project editor."));
                ui.label("Review the project name and config before pulling or building service images.");
                return;
            }
            ui.heading("What will happen");
            ui.add_space(4.0);
            summary_step(
                ui,
                "1",
                "Review",
                "Preview the Dockerfile and .dockerignore.",
            );
            summary_step(
                ui,
                "2",
                "Save",
                "Review any changes to existing files before saving.",
            );
            summary_step(
                ui,
                "3",
                "Build",
                &format!(
                    "Build {} on {}. The container starts separately.",
                    if self.image.trim().is_empty() {
                        "the image"
                    } else {
                        &self.image
                    },
                    machine_name(&self.target, hosts),
                ),
            );
            ui.add_space(4.0);
            section(ui, p.bg_subtle, |ui| {
                field_label(ui, "Port mapping");
                let port = if self.production {
                    80
                } else {
                    self.container_port
                };
                let address = if self.exposed { "0.0.0.0" } else { "127.0.0.1" };
                ui.horizontal_wrapped(|ui| {
                    ui.monospace(format!("{address}:{} → {port}", self.published_port));
                    let (label, color) = if self.exposed {
                        ("Public", p.warning)
                    } else {
                        ("Local only", p.success)
                    };
                    crate::docker::ui_kit::chip(ui, label, color);
                });
                field_label(
                    ui,
                    if self.compose {
                        "The generated Compose file uses this mapping."
                    } else {
                        "Apply this mapping when you create a container."
                    },
                );
            });
            if self.needs_upload() {
                ui.label("The build uploads a reviewed snapshot with common credential files and .git excluded.");
                if let Some(BuildPlan {
                    context: ReviewedContext::Snapshot(upload),
                    ..
                }) = &self.plan
                {
                    ui.label(format!(
                        "{} files · {} bytes to upload · {} entries excluded",
                        upload.files.len(),
                        upload.archive_bytes,
                        upload.excluded
                    ));
                }
            }
            if let Err(reason) = recipe {
                ui.colored_label(p.warning, reason);
            }
            let target = self.target_allowed(hosts);
            if let Some(facts) = self
                .facts
                .as_ref()
                .filter(|f| (self.profile.is_none() && f.manual_reason.is_some()) || f.existing_dockerfile)
            {
                let label = if facts.existing_dockerfile {
                    "Use existing Dockerfile in Builds"
                } else {
                    "Open Builds for a manual Dockerfile"
                };
                if ui
                    .add_enabled(target.is_ok(), egui::Button::new(label))
                    .on_disabled_hover_text(target.as_ref().err().copied().unwrap_or_default())
                    .clicked()
                {
                    docker.queue_existing_build(ExistingBuildHandoff {
                        compose_file: None,
                        machine: self.target.clone(),
                        binding: self.target_binding.clone(),
                        directory: self.directory.clone(),
                        image: self.image.clone(),
                        upload: self.needs_upload(),
                    });
                    self.handoff_machine = Some(self.target.clone());
                }
            }
            if let Err(reason) = target {
                ui.colored_label(p.warning, reason);
            }
        });
    }

    pub(super) fn footer(
        &mut self,
        ui: &mut Ui,
        hosts: &[SshRemoteHost],
        docker: &mut DockerPage,
        recipe: Result<Recipe, String>,
    ) -> bool {
        let mut cancel = false;
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
            egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
            |ui| {
                if self.is_stack() {
                    let allowed = self.target == self.source && self.target_allowed(hosts).is_ok();
                    if page::action_clicked(ui, allowed, page::focus_button(page::primary(ui, "Review in Compose")),
                        "Select the source machine as the build target.") {
                        let file = self.facts.as_ref().and_then(|f| f.manifests.compose_file());
                        docker.queue_existing_build(ExistingBuildHandoff {
                            compose_file: Some(file.unwrap_or_default()),
                            machine: self.source.clone(), binding: self.source_binding.clone(),
                            directory: self.directory.clone(), image: String::new(), upload: false,
                        });
                        self.handoff_machine = Some(self.source.clone());
                    }
                    cancel = ui.button("Cancel").clicked();
                    return;
                }
                let recipe_error = recipe.as_ref().err().map(String::as_str);
                let saving = self.save.iter().any(|file| file.pending.is_some());
                let blocked = recipe_error.or_else(|| self.target_allowed(hosts).err())
                    .or_else(|| saving.then_some("Wait for the SSH save to finish."));
                if page::action_clicked(
                    ui, recipe.is_ok(),
                    page::focus_button(page::primary(ui, "Review Dockerfile")),
                    recipe_error.unwrap_or_default(),
                ) {
                    self.plan = None;
                    self.preparing = None;
                    self.preview = Some(Preview::Dockerfile);
                    self.reveal_preview = true;
                }
                if page::action_clicked(
                    ui, blocked.is_none(),
                    page::focus_button(egui::Button::new("Preview build steps")),
                    blocked.unwrap_or_default(),
                ) {
                    self.preview = Some(Preview::Steps);
                    self.reveal_preview = true;
                    if self.preparing.is_none() {
                        self.plan = None;
                        self.error = recipe
                            .and_then(|recipe| self.prepare_build(ui.ctx(), hosts, recipe, docker))
                            .err();
                    }
                }
                cancel = ui
                    .add(page::focus_button(egui::Button::new("Cancel")))
                    .clicked();
            },
        );
        cancel
    }
}

fn summary_step(ui: &mut Ui, number: &str, title: &str, detail: &str) {
    let p = page::theme(ui);
    ui.horizontal_top(|ui| {
        crate::docker::ui_kit::chip(ui, number, p.info);
        ui.vertical(|ui| {
            ui.strong(title);
            field_label(ui, detail);
        });
    });
}
