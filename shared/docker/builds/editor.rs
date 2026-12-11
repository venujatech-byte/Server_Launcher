//! Handle form input, Buildx availability, and reviewed uploads.

use super::*;
use crate::docker::ui_kit::{
    chip, detail_card, form_dialog, form_header, form_label, form_section, form_segments, form_text,
};

impl Builds {
    pub(super) fn editor(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        stale: bool,
    ) {
        if let Some(result) = self.pending_buildx.as_ref().and_then(EditorTask::poll) {
            self.pending_buildx = None;
            self.buildx = Some(result);
        }
        if !stale && self.buildx.is_none() && self.pending_buildx.is_none() {
            let engine = engine.clone();
            match EditorTask::start(ui, "docker-buildx-probe", move |cancel| {
                BuildxFeatures::probe(&engine, cancel)
            }) {
                Ok(task) => self.pending_buildx = Some(task),
                Err(error) => self.buildx = Some(Err(error)),
            }
        }
        if let Some(result) = self.preparing.as_ref().and_then(EditorTask::poll) {
            self.preparing = None;
            match result {
                Ok(manifest) => self.manifest = Some(Arc::new(manifest)),
                Err(error) => self.error = Some(error),
            }
        }
        let mut close = false;
        form_dialog(ui.ctx(), "docker-build-editor", "New build", 520.0).show(ui.ctx(), |ui| {
            close = form_header(ui, "New build", engine_name, true);
            let remote = matches!(engine, Engine::Remote(_));
            if remote {
                let previous = self.draft.upload;
                form_segments(
                    ui,
                    &mut self.draft.upload,
                    &[(false, "SSH project folder"), (true, "Upload from This PC")],
                );
                if previous != self.draft.upload {
                    self.manifest = None;
                    self.preparing = None;
                    self.draft.directory.clear();
                }
            }
            let body_height = (ui.ctx().screen_rect().height() - 205.0).max(125.0);
            egui::ScrollArea::vertical()
                .min_scrolled_height(body_height)
                .max_height(body_height)
                .show(ui, |ui| {
                    form_section(ui, |ui| {
                        let folder = if remote && !self.draft.upload {
                            "Project folder on the SSH machine"
                        } else {
                            "Project folder on This PC"
                        };
                        ui.horizontal_wrapped(|ui| {
                            form_label(ui, folder);
                            if self.draft.directory.trim().is_empty() {
                                ui.colored_label(page::theme(ui).warning, "Required");
                            }
                        });
                        let changed =
                            form_text(ui, &mut self.draft.directory, "/home/user/my-project")
                                .changed();
                        let mut dockerfile_changed = false;
                        ui.columns(2, |columns| {
                            form_label(&mut columns[0], "Dockerfile, relative to the folder");
                            dockerfile_changed = form_text(
                                &mut columns[0],
                                &mut self.draft.dockerfile,
                                "Dockerfile",
                            )
                            .changed();
                            form_label(&mut columns[1], "Image tag");
                            form_text(&mut columns[1], &mut self.draft.tag, "my-app:dev");
                        });
                        if changed || dockerfile_changed {
                            self.manifest = None;
                            self.preparing = None;
                        }
                        if self.draft.upload {
                            self.upload_review(ui, engine);
                        }
                    });
                    form_section(ui, |ui| {
                        build_toggle(
                            ui,
                            &mut self.draft.pull,
                            "Pull updated base images",
                            "Checks the registry for newer base images.",
                        );
                        build_toggle(
                            ui,
                            &mut self.draft.no_cache,
                            "Ignore the build cache",
                            "Rebuilds every layer.",
                        );
                    });
                    form_section(ui, |ui| {
                        egui::collapsing_header::CollapsingState::load_with_default_open(
                            ui.ctx(),
                            ui.make_persistent_id("buildkit-secret"),
                            !self.draft.secret_id.is_empty() || !self.draft.secret_file.is_empty(),
                        )
                        .show_header(ui, |ui| {
                            ui.strong("BuildKit secret");
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    chip(ui, "Optional", page::theme(ui).text_muted);
                                },
                            );
                        })
                        .body(|ui| {
                            form_label(
                                ui,
                                "The build reads this file on the selected engine’s machine.",
                            );
                            ui.columns(2, |columns| {
                                form_label(&mut columns[0], "Secret ID");
                                form_text(
                                    &mut columns[0],
                                    &mut self.draft.secret_id,
                                    "e.g. npm_token",
                                );
                                form_label(&mut columns[1], "Absolute file path");
                                form_text(
                                    &mut columns[1],
                                    &mut self.draft.secret_file,
                                    "/path/on/the/engine/machine",
                                );
                            });
                        });
                    });
                });
            if let Some(error) = &self.error {
                ui.colored_label(page::theme(ui).danger, error);
            } else if let Some(Err(error)) = &self.buildx {
                ui.colored_label(page::theme(ui).warning, error);
            } else if stale {
                ui.colored_label(page::theme(ui).warning, "Wait for the engine connection.");
            } else if self.draft.directory.trim().is_empty() {
                ui.colored_label(
                    page::theme(ui).warning,
                    "Choose a project folder to continue.",
                );
            } else if self.pending_buildx.is_some() {
                form_label(ui, "Checking Buildx support…");
            }
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
                |ui| {
                    for (caption, check) in [("Build image", false), ("Check Dockerfile", true)] {
                        let blocked = match &self.buildx {
                            _ if stale => Some("Wait for the engine connection."),
                            _ if self.draft.directory.trim().is_empty() => {
                                Some("Choose a project folder first.")
                            }
                            Some(Err(error)) => Some(error.as_str()),
                            None => Some("Wait for the Buildx capability check."),
                            Some(Ok(features)) if check && !features.check => {
                                Some("This Buildx version does not support Dockerfile checks.")
                            }
                            Some(Ok(_)) if self.draft.upload && self.manifest.is_none() => {
                                Some("Review the upload before starting the build.")
                            }
                            _ => None,
                        };
                        if ui
                            .add_enabled(
                                blocked.is_none(),
                                page::focus_button(if check {
                                    egui::Button::new(caption)
                                } else {
                                    page::primary(ui, caption)
                                }),
                            )
                            .on_disabled_hover_text(blocked.unwrap_or_default())
                            .clicked()
                        {
                            match self.submit(engine, engine_name, queue, check) {
                                Ok(()) => close = true,
                                Err(error) => self.error = Some(error),
                            }
                        }
                    }
                    close |= ui.button("Cancel").clicked();
                },
            );
        });
        if close {
            self.open = false;
            self.error = None;
            self.manifest = None;
            self.preparing = None;
            self.buildx = None;
            self.pending_buildx = None;
        }
    }

    fn upload_review(&mut self, ui: &mut Ui, engine: &Engine) {
        if self.preparing.is_some() {
            ui.spinner();
            form_label(ui, "Preparing an upload snapshot locally.");
        } else if ui.button("Review upload").clicked() {
            self.error = self.prepare_upload(ui, engine).err();
        }
        if let Some(manifest) = &self.manifest {
            form_label(
                ui,
                &format!(
                    "Upload: {} files · {} bytes · {} entries excluded",
                    manifest.files.len(),
                    manifest.bytes,
                    manifest.excluded
                ),
            );
            form_label(
                ui,
                "Review every included path. Only this snapshot will be sent.",
            );
            egui::ScrollArea::vertical()
                .id_salt("docker-upload-manifest")
                .max_height(120.0)
                .show_rows(ui, 16.0, manifest.files.len(), |ui, rows| {
                    for path in &manifest.files[rows] {
                        ui.monospace(path);
                    }
                });
        }
    }

    fn prepare_upload(&mut self, ui: &Ui, engine: &Engine) -> Result<(), String> {
        if !matches!(engine, Engine::Remote(_)) || !self.draft.upload {
            return Err("Select an SSH engine for a context upload.".into());
        }
        let root = PathBuf::from(self.draft.directory.trim());
        if !root.is_absolute() {
            return Err("Enter an absolute local project folder.".into());
        }
        let dockerfile = self
            .draft
            .resolved_dockerfile(engine)
            .ok_or("Enter a Dockerfile path relative to the local project folder.")?;
        self.manifest = None;
        self.preparing = Some(EditorTask::start(
            ui,
            "docker-context-review",
            move |cancel| {
                super::super::context_upload::Manifest::review(&root, &dockerfile, cancel)
            },
        )?);
        Ok(())
    }

    fn submit(
        &mut self,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        check: bool,
    ) -> Result<(), String> {
        let mut spec = self.draft.clone();
        spec.dockerfile = spec
            .resolved_dockerfile(engine)
            .ok_or("Enter a Dockerfile path relative to the project folder.")?;
        spec.validate(engine)?;
        let upload = if spec.upload {
            let manifest = self
                .manifest
                .as_ref()
                .filter(|manifest| manifest.dockerfile == spec.dockerfile)
                .ok_or("Review the upload before starting the build.")?;
            Some(Arc::clone(manifest))
        } else {
            None
        };
        let show_job_output = spec.secret_file.trim().is_empty();
        self.enqueue(
            engine_name,
            queue,
            Request {
                engine: engine.clone(),
                spec,
                progress: Arc::new(Mutex::new(Progress {
                    show_job_output,
                    ..Progress::default()
                })),
                check,
                upload,
                recipe: None,
            },
        )
        .map(|_| ())
    }
}

fn build_toggle(ui: &mut Ui, value: &mut bool, title: &str, help: &str) {
    let palette = page::theme(ui);
    detail_card(ui, |ui| {
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 48.0).max(0.0);
            page::column(ui, width, 0.0, |ui| {
                ui.strong(title);
                form_label(ui, help);
            });
            let response = crate::remote_desktop::ui_kit::switch(ui, value, "", None, &palette)
                .on_hover_text(title);
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::Checkbox,
                    response.enabled(),
                    *value,
                    title,
                )
            });
        });
    });
}

impl<T: Send + 'static> EditorTask<T> {
    fn start(
        ui: &Ui,
        name: &str,
        run: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Result<Self, String> {
        let (send, receive) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let ctx = ui.ctx().clone();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                if send.send(run(&worker_cancel)).is_ok() {
                    ctx.request_repaint();
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Self { receive, cancel })
    }

    fn poll(&self) -> Option<Result<T, String>> {
        match self.receive.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Some(Err("The build review stopped unexpectedly.".into()))
            }
        }
    }
}
