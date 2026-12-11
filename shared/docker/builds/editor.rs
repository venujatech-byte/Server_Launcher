//! Handle form input, Buildx availability, and reviewed uploads.

use super::*;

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
            match EditorTask::start(ui, "docker-buildx-probe", move |cancel| BuildxFeatures::probe(&engine, cancel)) {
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
        page::dialog(ui.ctx(), "docker-build-editor", "New Build")
            .vscroll(true)
            .show(ui.ctx(), |ui| {
                page::dialog_style(ui);
                ui.label(engine_name);
                let remote = matches!(engine, Engine::Remote(_));
                if remote {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .selectable_value(&mut self.draft.upload, false, "SSH project folder")
                            .changed()
                            || ui
                                .selectable_value(
                                    &mut self.draft.upload,
                                    true,
                                    "Upload from This PC",
                                )
                                .changed()
                        {
                            self.manifest = None;
                            self.preparing = None;
                            self.draft.directory.clear();
                        }
                    });
                }
                ui.label(if remote && !self.draft.upload {
                    "Project folder on the SSH machine"
                } else {
                    "Project folder on This PC"
                });
                let changed = ui
                    .add(egui::TextEdit::singleline(&mut self.draft.directory).desired_width(360.0))
                    .changed();
                ui.label("Dockerfile relative to the project folder");
                if ui
                    .text_edit_singleline(&mut self.draft.dockerfile)
                    .changed()
                    || changed
                {
                    self.manifest = None;
                    self.preparing = None;
                }
                if self.draft.upload {
                    if self.preparing.is_some() {
                        ui.spinner();
                        ui.label("Preparing an upload snapshot locally.");
                    } else if ui.button("Review Upload").clicked() {
                        self.error = self.prepare_upload(ui, engine).err();
                    }
                    if let Some(manifest) = &self.manifest {
                        ui.label(format!(
                            "Upload: {} files · {} bytes · {} entries excluded",
                            manifest.files.len(),
                            manifest.bytes,
                            manifest.excluded
                        ));
                        ui.label("Review every included path. Only this snapshot will be sent.");
                        egui::ScrollArea::vertical()
                            .id_salt("docker-upload-manifest")
                            .max_height(145.0)
                            .show_rows(ui, 16.0, manifest.files.len(), |ui, rows| {
                                for path in &manifest.files[rows] {
                                    ui.monospace(path);
                                }
                            });
                    }
                }
                ui.label("Image tag");
                ui.add(egui::TextEdit::singleline(&mut self.draft.tag).hint_text("my-app:dev"));
                ui.checkbox(&mut self.draft.pull, "Pull updated base images");
                ui.checkbox(&mut self.draft.no_cache, "Ignore the build cache");
                ui.collapsing("BuildKit secret", |ui| {
                    ui.label("The build reads this file on the selected engine’s machine.");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.draft.secret_id)
                            .hint_text("Secret ID"),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.draft.secret_file)
                            .hint_text("Absolute secret file path"),
                    );
                });
                if stale {
                    ui.colored_label(page::theme(ui).warning, "Wait for the engine connection.");
                }
                if let Some(error) = &self.error {
                    ui.colored_label(page::theme(ui).danger, error);
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                    if let Some(Err(error)) = &self.buildx {
                        ui.colored_label(page::theme(ui).warning, error);
                    } else if self.pending_buildx.is_some() {
                        ui.spinner();
                        ui.label("Checking Buildx support.");
                    }
                    for (caption, check) in [("Check Dockerfile", true), ("Build Image", false)] {
                        let blocked = match &self.buildx {
                            _ if stale => Some("Wait for the engine connection."),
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
                            .add_enabled(blocked.is_none(), page::focus_button(if check {
                                egui::Button::new(caption)
                            } else {
                                page::primary(ui, caption)
                            }))
                            .on_disabled_hover_text(blocked.unwrap_or_default())
                            .clicked()
                        {
                            match self.submit(engine, engine_name, queue, check) {
                                Ok(()) => close = true,
                                Err(error) => self.error = Some(error),
                            }
                        }
                    }
                });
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
        self.preparing = Some(EditorTask::start(ui, "docker-context-review", move |cancel| {
            super::super::context_upload::Manifest::review(&root, &dockerfile, cancel)
        })?);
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
