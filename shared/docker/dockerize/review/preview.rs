//! Render Dockerfile review, save controls, and the build submission preview.

use super::*;

impl ProjectReview {
    pub(super) fn show_preview(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost], docker: &mut DockerPage) {
        match self.preview {
            Some(Preview::Dockerfile) => {
                if let Ok(recipe) = self.recipe() {
                    ui.heading("Dockerfile");
                    show_code(ui, &recipe.dockerfile);
                    ui.collapsing(".dockerignore", |ui| show_code(ui, &recipe.ignore));
                    if let Some(compose) = &recipe.compose {
                        ui.collapsing("compose.yaml", |ui| show_code(ui, compose));
                    }
                    let busy = self.preparing_save.is_some()
                        || self.save.iter().any(|file| file.pending.is_some());
                    let waiting = "Wait for the current file operation to finish.";
                    let caption = if self.source == "local" {
                        "Review files to save"
                    } else {
                        "Review files to save on This PC"
                    };
                    if self.source != "local" && self.directory.starts_with('/') {
                        if let Some(host) = hosts.iter().find(|host| host.id == self.source) {
                            if ui
                                .add_enabled(!busy, egui::Button::new("Review files to save on SSH"))
                                .on_disabled_hover_text(waiting)
                                .clicked()
                            {
                                let directory = self.directory.clone();
                                let host = host.clone();
                                let recipe = recipe.clone();
                                self.save.clear();
                                self.error = None;
                                self.save_destination = Some(format!("{} · {directory}", host.name));
                                match start_review(ui.ctx(), move |cancel| {
                                    dockerize_remote_files::prepare(host, directory, recipe, cancel)
                                }) {
                                    Ok(task) => self.preparing_save = Some(task),
                                    Err(error) => self.error = Some(error),
                                }
                            }
                        }
                    }
                    if ui.add_enabled(!busy, egui::Button::new(caption)).on_disabled_hover_text(waiting).clicked() {
                        let root = if self.source == "local" && !self.directory.is_empty() {
                            Some(std::path::PathBuf::from(&self.directory))
                        } else {
                            crate::file_picker::FileDialog::new().pick_folder()
                        };
                        if let Some(root) = root {
                            self.save.clear();
                            self.save_destination = Some(format!("This PC · {}", root.display()));
                            self.error = self.prepare_save(&root, recipe).err();
                        }
                    }
                    if self.preparing_save.is_some() {
                        ui.spinner();
                        ui.label("Reading existing files on the source machine.");
                    }
                    if let Some(destination) = self
                        .save_destination
                        .as_ref()
                        .filter(|_| !self.save.is_empty())
                    {
                        ui.label(destination);
                    }
                    for file in &mut self.save {
                        ui.group(|ui| {
                            ui.label(file.asset.name());
                            if file.saved {
                                ui.colored_label(page::theme(ui).success, "Saved");
                                return;
                            }
                            if file.pending.is_some() {
                                ui.spinner();
                                ui.label("Saving…");
                                return;
                            }
                            let diff = match &file.review {
                                FileReview::Local(review) => review.diff(),
                                FileReview::Remote(review) => review.diff(),
                            };
                            if let Some(diff) = &diff {
                                ui.collapsing("File changes", |ui| show_code(ui, diff));
                                ui.checkbox(
                                    &mut file.approved,
                                    "Replace this file with the reviewed version",
                                );
                            }
                            if page::action_clicked(
                                ui, !busy && (diff.is_none() || file.approved),
                                egui::Button::new("Save file"),
                                if busy { waiting } else { "Approve the file changes first." },
                            ) {
                                self.error = None;
                                match &file.review {
                                    FileReview::Local(review) => match review.apply(file.approved) {
                                        Ok(()) => file.mark_saved(self.facts.as_mut().filter(|_| self.source == "local")),
                                        Err(error) => self.error = Some(error),
                                    },
                                    FileReview::Remote(review) => {
                                        let review = review.clone();
                                        let approved = file.approved;
                                        match start_review(ui.ctx(), move |_| review.apply(approved)) {
                                            Ok(task) => file.pending = Some(task),
                                            Err(error) => self.error = Some(error),
                                        }
                                    }
                                }
                            }
                        });
                    }
                }
            }
            Some(Preview::Steps) => {
                ui.heading("Build steps");
                if self.profile.is_some_and(|p| p.setup == Setup::Service) {
                    ui.label("Build from the generated files only.");
                } else {
                    ui.label(format!("Read {} on {}.", self.directory, machine_name(&self.source, hosts)));
                }
                if self.preparing.is_some() {
                    ui.spinner();
                    ui.label("Checking the build engine and reviewing the context.");
                }
                let Some(plan) = &self.plan else { return };
                if let ReviewedContext::Snapshot(upload) = &plan.context {
                    ui.collapsing(
                        format!("Review {} context paths", upload.files.len()),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("dockerize-upload-paths")
                                .max_height(140.0)
                                .show_rows(ui, 16.0, upload.files.len(), |ui, rows| {
                                    for path in &upload.files[rows] {
                                        ui.monospace(path);
                                    }
                                });
                        },
                    );
                } else {
                    ui.label("Buildx will read the SSH project folder when the job runs, using its effective ignore rules and the generated exclusions.");
                }
                ui.label(format!(
                    "Build and load {} on {} · {}.",
                    self.image,
                    machine_name(&self.target, hosts),
                    plan.engine.target().context()
                ));
                let busy = self.last_build.as_ref().is_some_and(|build| build.job.state().active());
                if ui
                    .add_enabled(!busy, page::focus_button(page::primary(ui, "Build Image")))
                    .on_disabled_hover_text("A Dockerize build is already active.")
                    .clicked()
                {
                    let Some(plan) = self.take_build_plan() else { return };
                    match docker.submit_dockerize(
                        plan.engine,
                        plan.service_root.as_ref().map_or_else(|| self.directory.clone(),
                            |root| root.path().to_string_lossy().into_owned()),
                        self.image.clone(),
                        plan.context,
                        (self.console.clone(), ui.ctx().clone()),
                    ) {
                        Ok(job) => {
                            self.last_build = Some(BuildResult {
                                job,
                                machine: self.target.clone(),
                                binding: self.target_binding.clone(),
                                image: self.image.clone(),
                                create: ImageHandoff::Create {
                                    published: self.published_port,
                                    container: if self.production {
                                        80
                                    } else {
                                        self.container_port
                                    },
                                    exposed: self.exposed,
                                },
                            });
                            self.error = None;
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
            }
            None => {}
        }
    }

}
