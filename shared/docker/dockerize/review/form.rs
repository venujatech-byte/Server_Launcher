//! Collect project options, detect metadata, and generate reviewed recipes.

use super::*;

impl ProjectReview {
    pub(super) fn form(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost]) {
        card(page::theme(ui).bg_subtle).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut changed = ui
                .horizontal_wrapped(|ui| {
                    let mut updated = ui
                        .selectable_value(&mut self.production, true, "Production static")
                        .changed();
                    updated |= ui
                        .selectable_value(&mut self.production, false, "Development")
                        .changed();
                    updated
                })
                .inner;
            ui.add_space(8.0);
            let source_changed = machine_picker(ui, "Source", &mut self.source, hosts);
            let directory_changed = ui
                .add(
                    egui::TextEdit::singleline(&mut self.directory)
                        .hint_text("Project folder")
                        .desired_width(f32::INFINITY),
                )
                .changed();
            if source_changed || directory_changed {
                self.source_binding = hosts
                    .iter()
                    .find(|host| host.id == self.source)
                    .map(crate::docker::ssh_engine::profile_binding);
                self.clear_detection();
            }
            ui.horizontal_wrapped(|ui| {
                if self.detecting.is_some() {
                    ui.spinner();
                    ui.label("Reading project metadata");
                } else if ui.button("Detect Project").clicked() {
                    self.clear_detection();
                    self.error = self.detect(ui.ctx(), hosts).err();
                }
            });
            ui.add_space(6.0);
            if machine_picker(ui, "Build on", &mut self.target, hosts) {
                self.target_binding = hosts
                    .iter()
                    .find(|host| host.id == self.target)
                    .map(crate::docker::ssh_engine::profile_binding);
                changed = true;
            }
            egui::Grid::new("dockerize-review-facts")
                .spacing([12.0, 4.0])
                .striped(true)
                .max_col_width((ui.available_width() * 0.64).max(85.0))
                .show(ui, |ui| {
                    ui.colored_label(page::theme(ui).text_muted, "Framework");
                    ui.label(self.facts.as_ref().map_or("Awaiting detection", |facts| {
                        facts.framework.unwrap_or("Unrecognized")
                    }));
                    ui.end_row();
                    ui.colored_label(page::theme(ui).text_muted, "Lock file");
                    ui.label(
                        self.facts.as_ref().map_or(
                            "Awaiting detection".into(),
                            |facts| match facts.lock {
                                LockStatus::Locked {
                                    manager: dockerize::PackageManager::Npm,
                                    file,
                                } => format!("{file} · npm ci"),
                                LockStatus::Locked { file, .. } => file.into(),
                                LockStatus::Unlocked => "No lockfile".into(),
                                LockStatus::Conflicting => "Conflicting lockfiles".into(),
                            },
                        ),
                    );
                    ui.end_row();
                    ui.colored_label(page::theme(ui).text_muted, "Node");
                    changed |= ui
                        .add(egui::TextEdit::singleline(&mut self.node).desired_width(95.0))
                        .changed();
                    ui.end_row();
                    if let Some(declared) =
                        self.facts.as_ref().and_then(|facts| facts.node.as_deref())
                    {
                        ui.colored_label(page::theme(ui).text_muted, "engines.node");
                        ui.label(declared);
                        ui.end_row();
                    }
                    if self.production {
                        ui.colored_label(page::theme(ui).text_muted, "Build command");
                        let command = self
                            .facts
                            .as_ref()
                            .and_then(|facts| facts.build_script.as_deref());
                        let label = ui.monospace(if command.is_some() {
                            "npm run build"
                        } else {
                            "—"
                        });
                        if let Some(command) = command {
                            label.on_hover_text(command);
                        }
                        ui.end_row();
                        ui.colored_label(page::theme(ui).text_muted, "Output folder");
                        changed |= ui
                            .add(egui::TextEdit::singleline(&mut self.output).desired_width(130.0))
                            .changed();
                        ui.end_row();
                    } else {
                        ui.colored_label(page::theme(ui).text_muted, "Vite port");
                        if ui
                            .add(egui::DragValue::new(&mut self.container_port).range(1..=u16::MAX))
                            .changed()
                        {
                            self.startup = dev_command_json(self.container_port);
                            changed = true;
                        }
                        ui.end_row();
                    }
                    ui.colored_label(page::theme(ui).text_muted, "Image tag");
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.image)
                                .desired_width(160.0)
                                .hint_text("my-app:dev"),
                        )
                        .changed();
                    ui.end_row();
                    ui.colored_label(page::theme(ui).text_muted, "Published port");
                    changed |= ui
                        .add(egui::DragValue::new(&mut self.published_port).range(1..=u16::MAX))
                        .changed();
                    ui.end_row();
                });
            if self.production {
                changed |= ui.checkbox(&mut self.spa, "Use SPA fallback").changed();
            } else {
                ui.colored_label(page::theme(ui).text_muted, "Startup command (JSON array)");
                changed |= ui
                    .add(
                        egui::TextEdit::multiline(&mut self.startup)
                            .code_editor()
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    )
                    .changed();
            }
            changed |= ui
                .checkbox(&mut self.exposed, "Expose on network")
                .changed();
            if self.exposed {
                ui.colored_label(
                    page::theme(ui).warning,
                    "Public · Docker port publishing can bypass host firewall rules.",
                );
            }
            changed |= ui
                .checkbox(&mut self.compose, "Include compose.yaml")
                .changed();
            if self.facts.as_ref().is_some_and(|facts| {
                facts.lock == LockStatus::Unlocked && facts.manual_reason.is_none()
            }) {
                changed |= ui
                    .checkbox(
                        &mut self.allow_unlocked,
                        "Allow npm install without a lockfile",
                    )
                    .changed();
                ui.colored_label(page::theme(ui).warning, templates::INSTALL_WARNING);
            }
            if changed {
                self.clear_preview();
            }
        });
    }

    pub(super) fn summary(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost], docker: &mut DockerPage) -> bool {
        card(page::theme(ui).bg_subtle).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.heading("What will happen");
            ui.add_space(4.0);
            ui.label("Generate a Dockerfile and .dockerignore for this project.");
            if self.production {
                ui.label("Build the static app and serve the reviewed output with Nginx.");
            } else {
                ui.label("Use the reviewed development command when a container starts.");
            }
            let container_port = if self.production { 80 } else { self.container_port };
            let address = if self.exposed { "0.0.0.0" } else { "127.0.0.1" };
            ui.monospace(format!("{address}:{} → {container_port}", self.published_port));
            if self.needs_upload() {
                ui.label("Upload the reviewed snapshot with common credential files and .git excluded.");
                if let Some(BuildPlan { context: ReviewedContext::Snapshot(upload), .. }) = &self.plan {
                    ui.label(format!("{} files · {} bytes to upload · {} entries excluded", upload.files.len(), upload.archive_bytes, upload.excluded));
                }
            }
            let recipe = self.recipe();
            if let Err(reason) = &recipe {
                ui.colored_label(page::theme(ui).warning, reason);
            }
            let target = self.target_allowed(hosts);
            if let Some(facts) = self.facts.as_ref().filter(|facts| facts.manual_reason.is_some() || facts.existing_dockerfile) {
                let label = if facts.existing_dockerfile { "Use existing Dockerfile in Builds" } else { "Open Builds for a manual Dockerfile" };
                if ui
                    .add_enabled(target.is_ok(), egui::Button::new(label))
                    .on_disabled_hover_text(target.as_ref().err().copied().unwrap_or_default())
                    .clicked()
                {
                    docker.queue_existing_build(ExistingBuildHandoff {
                        machine: self.target.clone(),
                        binding: self.target_binding.clone(),
                        directory: self.directory.clone(),
                        image: self.image.clone(),
                        upload: self.needs_upload(),
                    });
                    self.handoff_machine = Some(self.target.clone());
                }
            }
            if let Err(reason) = &target {
                ui.colored_label(page::theme(ui).warning, *reason);
            }
            ui.add_space(10.0);
            let action_width = egui::vec2(ui.available_width(), 0.0);
            if ui.add_enabled(recipe.is_ok(), page::focus_button(page::primary(ui, "Review Dockerfile").min_size(action_width))).clicked() {
                self.preview = Some(Preview::Dockerfile);
            }
            if ui.add_enabled(recipe.is_ok() && target.is_ok(), egui::Button::new("Preview build steps").min_size(action_width)).clicked() {
                self.preview = Some(Preview::Steps);
                if self.plan.is_none() && self.preparing.is_none() {
                    self.error = recipe.and_then(|recipe| self.prepare_build(ui.ctx(), hosts, recipe, docker)).err();
                }
            }
            ui.colored_label(page::theme(ui).text_muted, "Saving files and building the image are separate steps. Building never starts the app.");
            ui.button("Cancel").clicked()
        }).inner
    }

    pub(super) fn needs_upload(&self) -> bool {
        self.source == "local" && self.target != "local"
    }

    pub(super) fn target_allowed(&self, hosts: &[SshRemoteHost]) -> Result<(), &'static str> {
        if self.target != "local" && !hosts.iter().any(|host| host.id == self.target) {
            return Err("Choose an available build machine.");
        }
        if self.source != "local" && self.target != self.source {
            return Err(
                "Build SSH sources on their source machine, or choose a local project to upload.",
            );
        }
        Ok(())
    }

    pub(super) fn recipe(&self) -> Result<Recipe, String> {
        let facts = self.facts.as_ref().ok_or("Detect the project first.")?;
        if let Some(reason) = facts.manual_reason {
            return Err(reason.into());
        }
        if crate::docker::registry::Destination::parse(&self.image).is_none() {
            return Err("Enter an image tag such as my-app:dev.".into());
        }
        let startup: Vec<String>;
        let mode = if self.production {
            Mode::Production {
                output: &self.output,
                spa: self.spa,
            }
        } else {
            startup = serde_json::from_str(&self.startup)
                .map_err(|_| "Enter the startup command as a JSON string array.")?;
            Mode::Development {
                startup: &startup,
                port: self.container_port,
            }
        };
        templates::generate(
            facts,
            mode,
            &self.node,
            self.allow_unlocked,
            self.compose.then_some(Compose {
                image: &self.image,
                published_port: self.published_port,
                expose_on_network: self.exposed,
            }),
        )
    }

    fn detect(&mut self, ctx: &Context, hosts: &[SshRemoteHost]) -> Result<(), String> {
        let directory = self.directory.clone();
        let host = if self.source == "local" {
            if !Path::new(&directory).is_absolute() {
                return Err("Enter an absolute project folder on This PC.".into());
            }
            None
        } else {
            Some(
                hosts
                    .iter()
                    .find(|host| host.id == self.source)
                    .cloned()
                    .ok_or("Choose an available source machine.")?,
            )
        };
        self.detecting = Some(ReviewTask::start(ctx, move |cancel| match host {
            Some(host) => dockerize::detect_remote(&host, &directory, cancel),
            None => dockerize::detect_local(Path::new(&directory)).map(|facts| (directory, facts)),
        })?);
        Ok(())
    }

}

pub(super) fn dev_command_json(port: u16) -> String {
    serde_json::to_string(&templates::development_startup(port)).unwrap()
}
