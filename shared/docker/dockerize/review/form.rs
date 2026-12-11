//! Collect project options, detect metadata, and generate reviewed recipes.

use super::*;

impl ProjectReview {
    pub(super) fn mode_tabs(&mut self, ui: &mut Ui) {
        let was_production = self.production;
        ui.horizontal_wrapped(|ui| {
            card(page::theme(ui).bg_input)
                .inner_margin(3.0)
                .rounding(100.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        page::filter(ui, &mut self.production, true, "Production static");
                        page::filter(ui, &mut self.production, false, "Development");
                    });
                });
            let description = if self.production {
                "Builds your app and serves the finished files with Nginx."
            } else {
                "Runs the development server inside the container."
            };
            field_label(ui, description);
        });
        if was_production != self.production {
            self.clear_preview();
        }
    }

    pub(super) fn form(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost]) {
        let p = page::theme(ui);
        section(ui, p.bg_card, |ui| self.project_folder(ui, hosts));
        let mut changed = section(ui, p.bg_card, |ui| self.detected_setup(ui));
        changed |= section(ui, p.bg_card, |ui| self.image_and_port(ui));
        if changed {
            self.clear_preview();
        }
    }

    fn project_folder(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost]) {
        field_label(ui, "Project folder");
        let width = ui.available_width();
        let wide = width >= 530.0;
        let folder_fields = |ui: &mut Ui| {
            let source_changed = machine_picker(ui, "Source", &mut self.source, hosts);
            let reserve = if wide { 196.0 } else { 0.0 };
            let path_width = ui.available_width() - reserve;
            let directory_changed = ui
                .add_sized(
                    [path_width, ui.spacing().interact_size.y],
                    crate::docker::ui_kit::text_input(
                        ui, egui::TextEdit::singleline(&mut self.directory).font(egui::TextStyle::Monospace),
                        "Absolute project path",
                    ).desired_width(f32::INFINITY),
                )
                .changed();
            if source_changed || directory_changed {
                self.source_binding = hosts
                    .iter()
                    .find(|host| host.id == self.source)
                    .map(crate::docker::ssh_engine::profile_binding);
                self.clear_detection();
            }
            if wide {
                self.detect_controls(ui, hosts);
            }
        };
        if width >= 300.0 {
            ui.horizontal_top(folder_fields);
        } else {
            ui.vertical(folder_fields);
        }
        if !wide {
            ui.horizontal_wrapped(|ui| self.detect_controls(ui, hosts));
        }
        ui.horizontal_wrapped(|ui| {
            field_label(ui, "Build on");
            if machine_picker(ui, "Build on", &mut self.target, hosts) {
                self.target_binding = hosts
                    .iter()
                    .find(|host| host.id == self.target)
                    .map(crate::docker::ssh_engine::profile_binding);
                self.clear_preview();
            }
            let engine = if self.target == "local" {
                "Local engine"
            } else {
                "SSH engine"
            };
            crate::docker::ui_kit::chip(ui, engine, page::theme(ui).text_muted);
        });
    }

    fn detect_controls(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost]) {
        if self.detecting.is_some() {
            ui.spinner();
            ui.label("Reading project metadata");
            return;
        }
        let detected = self.facts.is_some();
        if detected {
            let label = format!("{}  Detected", crate::lucide::CHECK);
            crate::docker::ui_kit::chip(ui, &label, page::theme(ui).success);
        }
        let label = if detected {
            "Detect again"
        } else {
            "Detect project"
        };
        if ui
            .add(page::focus_button(egui::Button::new(label)))
            .clicked()
        {
            self.clear_detection();
            self.error = self.detect(ui.ctx(), hosts).err();
        }
    }

    fn detected_setup(&mut self, ui: &mut Ui) -> bool {
        let p = page::theme(ui);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Detected setup");
            if self.facts.is_some() {
                crate::docker::ui_kit::chip(ui, "Read from package.json", p.text_muted);
            }
        });
        let mut changed = false;
        let facts = self.facts.as_ref();
        let can_opt_in_without_lock =
            facts.is_some_and(|f| f.lock == LockStatus::Unlocked && f.manual_reason.is_none());
        // Keep the first three fields aligned as a group, with a stacked layout at narrow widths.
        field_row(ui, 3, 410.0, |index, ui| match index {
            0 => {
                field_label(ui, "Framework");
                ui.label(facts.map_or("Awaiting detection", |f| {
                    f.framework.unwrap_or("Unrecognized")
                }));
            }
            1 => {
                field_label(ui, "Lock file");
                match facts.map(|f| &f.lock) {
                    Some(LockStatus::Locked { manager, file }) => {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(*file);
                            if *manager == dockerize::PackageManager::Npm {
                                crate::docker::ui_kit::chip(ui, "npm ci", p.success);
                            }
                        });
                    }
                    Some(LockStatus::Unlocked) => {
                        ui.label("No lockfile");
                    }
                    Some(LockStatus::Conflicting) => {
                        ui.label("Conflicting lockfiles");
                    }
                    None => {
                        ui.label("Awaiting detection");
                    }
                }
            }
            _ => {
                field_label(ui, "Node version");
                changed |= text_field(ui, &mut self.node, "");
                if let Some(range) = facts.and_then(|f| f.node.as_deref()) {
                    field_label(ui, &format!("engines.node  {range}"));
                }
            }
        });
        if self.production {
            field_row(ui, 3, 410.0, |index, ui| match index {
                0 => {
                    field_label(ui, "Build command");
                    if let Some(command) = facts.and_then(|f| f.build_script.as_deref()) {
                        ui.monospace("npm run build").on_hover_text(command);
                    } else {
                        ui.label("—");
                    }
                }
                1 => {
                    field_label(ui, "Output folder");
                    changed |= text_field(ui, &mut self.output, "Detected output folder");
                }
                _ => {
                    field_label(ui, "Container port");
                    ui.label("80");
                }
            });
        } else {
            let port = |ui: &mut Ui, review: &mut Self| {
                field_label(ui, "Vite port");
                let changed = port_field(ui, &mut review.container_port);
                if changed {
                    review.startup = dev_command_json(review.container_port);
                }
                changed
            };
            let command = |ui: &mut Ui, review: &mut Self| {
                ui.horizontal_wrapped(|ui| {
                    field_label(ui, "Startup command (JSON array)");
                    let (status, color) =
                        if serde_json::from_str::<Vec<String>>(&review.startup).is_ok() {
                            ("Valid JSON", p.success)
                        } else {
                            ("Invalid JSON array", p.warning)
                        };
                    crate::docker::ui_kit::chip(ui, status, color);
                });
                ui.add(
                    egui::TextEdit::multiline(&mut review.startup)
                        .code_editor()
                        .margin(egui::Margin::symmetric(8.0, 4.0))
                        .desired_rows(1)
                        .desired_width(f32::INFINITY),
                )
                .changed()
            };
            if ui.available_width() >= 460.0 {
                ui.horizontal_top(|ui| {
                    changed |= page::column(ui, 104.0, 0.0, |ui| port(ui, self));
                    changed |= page::column(ui, ui.available_width(), 0.0, |ui| command(ui, self));
                });
            } else {
                changed |= port(ui, self);
                changed |= command(ui, self);
            }
        }
        if can_opt_in_without_lock {
            ui.add_space(4.0);
            changed |= ui
                .checkbox(
                    &mut self.allow_unlocked,
                    "Allow npm install without a lockfile",
                )
                .changed();
            ui.colored_label(p.warning, templates::INSTALL_WARNING);
        }
        changed
    }

    fn image_and_port(&mut self, ui: &mut Ui) -> bool {
        let p = page::theme(ui);
        ui.strong("Image and port");
        let mut changed = false;
        field_row(ui, 2, 310.0, |index, ui| {
            if index == 0 {
                field_label(ui, "Image tag");
                changed |= text_field(ui, &mut self.image, "my-app:dev");
            } else {
                field_label(ui, "Published port");
                changed |= port_field(ui, &mut self.published_port);
            }
        });
        let mut options = Vec::new();
        if self.production {
            options.push((
                &mut self.spa,
                "SPA fallback",
                "Serve index.html for unknown routes.",
            ));
        }
        options.push((
            &mut self.exposed,
            "Expose on network",
            "Off keeps the host binding on 127.0.0.1.",
        ));
        options.push((
            &mut self.compose,
            "Include compose.yaml",
            "Adds a ready-to-run Compose file.",
        ));
        let count = options.len();
        field_row(ui, count, count as f32 * 165.0, |index, ui| {
            let (value, title, detail) = &mut options[index];
            card(p.bg_subtle)
                .inner_margin(egui::Margin::symmetric(7.0, 2.0))
                .show(ui, |ui| {
                    changed |= crate::remote_desktop::ui_kit::switch(ui, value, title, None, &p)
                        .on_hover_text(*detail)
                        .changed();
                });
        });
        if self.exposed {
            ui.colored_label(
                p.warning,
                "Public · Docker port publishing can bypass host firewall rules.",
            );
        }
        changed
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
                .filter(|f| f.manual_reason.is_some() || f.existing_dockerfile)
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
                if ui
                    .add_enabled(
                        recipe.is_ok(),
                        page::focus_button(page::primary(ui, "Review Dockerfile")),
                    )
                    .clicked()
                {
                    self.preview = Some(Preview::Dockerfile);
                    self.reveal_preview = true;
                }
                if ui
                    .add_enabled(
                        recipe.is_ok() && self.target_allowed(hosts).is_ok(),
                        page::focus_button(egui::Button::new("Preview build steps")),
                    )
                    .clicked()
                {
                    self.preview = Some(Preview::Steps);
                    self.reveal_preview = true;
                    if self.plan.is_none() && self.preparing.is_none() {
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

fn field_label(ui: &mut Ui, title: &str) {
    ui.colored_label(page::theme(ui).text_muted, title);
}

fn text_field(ui: &mut Ui, value: &mut String, hint: &str) -> bool {
    ui.add_sized(
        [ui.available_width(), ui.spacing().interact_size.y],
        crate::docker::ui_kit::text_input(ui, egui::TextEdit::singleline(value), hint).desired_width(f32::INFINITY),
    )
    .changed()
}

fn port_field(ui: &mut Ui, port: &mut u16) -> bool {
    ui.add_sized(
        [ui.available_width(), ui.spacing().interact_size.y],
        egui::DragValue::new(port).range(1..=u16::MAX),
    )
    .changed()
}

fn field_row(ui: &mut Ui, count: usize, min_width: f32, mut field: impl FnMut(usize, &mut Ui)) {
    if ui.available_width() >= min_width {
        ui.columns(count, |columns| {
            for (index, column) in columns.iter_mut().enumerate() {
                field(index, column);
            }
        });
    } else {
        for index in 0..count {
            field(index, ui);
        }
    }
}

fn section<R>(ui: &mut Ui, fill: Color32, content: impl FnOnce(&mut Ui) -> R) -> R {
    card(fill)
        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui)
        })
        .inner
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
