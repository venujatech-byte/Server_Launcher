//! Prepare and display the local build context before SSH upload.

use super::*;
use crate::docker::ui_kit::form_label;

impl Builds {
    pub(super) fn upload_review(&mut self, ui: &mut Ui, engine: &Engine) {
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
        self.preparing = Some(EditorTask::launch(
            ui.ctx(),
            "docker-context-review",
            move |cancel| {
                super::super::context_upload::Manifest::review(&root, &dockerfile, cancel)
            },
        )?);
        Ok(())
    }
}
