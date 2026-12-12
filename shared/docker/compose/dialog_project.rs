//! Open projects and create Compose files without overwriting an existing file.

use super::*;
use crate::docker::ui_kit::{form_dialog, form_header, form_label, form_section, form_text};

fn create(
    engine: Engine,
    project: Project,
    service: String,
    image: String,
) -> Result<Project, String> {
    project.validate(&engine)?;
    if !valid_name(&service, true) || !valid_reference(&image) {
        return Err("Enter a valid service name and image reference.".into());
    }
    let file = project.files.first().ok_or("Enter the new file path.")?;
    let directory = parent(&engine, file).ok_or("Choose an existing folder for the new file.")?;
    if directory != project.directory {
        return Err("Create the file directly inside the chosen project directory.".into());
    }
    let content = format!("services:\n  {service:?}:\n    image: {image:?}\n");
    match &engine {
        Engine::Local(_) => {
            let mut temporary =
                tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
            temporary
                .write_all(content.as_bytes())
                .and_then(|()| temporary.as_file().sync_all())
                .map_err(|error| error.to_string())?;
            temporary.persist_noclobber(file).map_err(|_| {
                "Could not create the Compose file. The destination may already exist.".to_owned()
            })?;
        }
        Engine::Remote(ssh) => {
            let temp = super::super::quote_posix(&format!(
                "{directory}/.server-launcher-compose.XXXXXXXX"
            ));
            let script = format!(
                r#"umask 077
temp=$(mktemp -- {temp}) || exit 1
trap 'rm -f -- "$temp"' 0
trap 'exit 125' HUP INT TERM
printf '%s' {} > "$temp" || exit 1
ln -T -- "$temp" {}
"#,
                super::super::quote_posix(&content),
                super::super::quote_posix(file)
            );
            capture(crate::docker::ssh_engine::build_docker_binary_ssh_command(&ssh.host, &script),
                "Could not confirm creation of the remote Compose file. Check the path and whether the file already exists.")?;
        }
    }
    Ok(project)
}

impl Compose {
    pub(super) fn render_editor(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        stale: bool,
    ) {
        let editor = self.editor.as_mut().expect("editor open");
        let mut dismiss = false;
        let mut opened = None;
        let title = if editor.create {
            "New Compose project"
        } else {
            "Open Compose project"
        };
        form_dialog(ui.ctx(), "compose-project-editor", title, 580.0)
            .show(ui.ctx(), |ui| {
                dismiss = form_header(ui, title, engine_name, self.pending_create.is_none());
                let body_height = (ui.ctx().screen_rect().height() - 175.0).max(110.0);
                egui::ScrollArea::vertical()
                    .min_scrolled_height(body_height)
                    .max_height(body_height)
                    .show(ui, |ui| {
                        form_section(ui, |ui| {
                            form_label(ui, "Project name");
                            form_text(ui, &mut editor.name, "my-project");
                            form_label(ui, "Project directory");
                            form_text(ui, &mut editor.directory, "Absolute path on this machine");
                            form_label(ui, if editor.create { "New Compose file" } else { "Compose files" });
                            ui.add(crate::docker::ui_kit::text_input(ui, egui::TextEdit::multiline(&mut editor.files).font(egui::TextStyle::Monospace), "/path/to/compose.yaml")
                                .desired_width(f32::INFINITY).desired_rows(3));
                            if !editor.create {
                                ui.horizontal_wrapped(|ui| {
                                    form_label(ui, "One absolute path per line, on this machine.");
                                    if matches!(engine, Engine::Local(_)) && ui.button(format!("{}  Browse files", crate::lucide::FOLDER_OPEN)).clicked() {
                                        if let Some(files) = rfd::FileDialog::new().add_filter("Compose YAML", &["yaml", "yml"]).pick_files() {
                                            if let Some(first) = files.first().and_then(|path| path.parent()) {
                                                editor.directory = first.to_string_lossy().into_owned();
                                            }
                                            editor.files = files.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>().join("\n");
                                        }
                                    }
                                });
                            } else {
                                ui.columns(2, |columns| {
                                    form_label(&mut columns[0], "Service name");
                                    form_text(&mut columns[0], &mut editor.service, "web");
                                    form_label(&mut columns[1], "Service image");
                                    form_text(&mut columns[1], &mut editor.image, "nginx:alpine");
                                });
                                form_label(ui, "Creates one Compose file in an existing directory. Existing files are preserved.");
                            }
                        });
                    });
                if let Some(error) = &editor.error { ui.colored_label(page::theme(ui).danger, error); }
                if self.pending_create.is_some() { ui.spinner(); }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let button = page::primary(ui, if editor.create { "Create file" } else { "Open project" });
                    let blocked = blocked_request(stale, self.pending_create.is_some(), "A Compose file is being created.");
                    if ui.add_enabled(blocked.is_none(), page::focus_button(button))
                        .on_disabled_hover_text(blocked.unwrap_or_default()).clicked() {
                        let project = Project {
                            name: editor.name.trim().into(),
                            directory: editor.directory.trim().into(),
                            files: editor.files.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect(),
                        };
                        if let Err(error) = project.validate(engine) {
                            editor.error = Some(error);
                        } else if editor.create && project.files.len() != 1 {
                            editor.error = Some("Enter exactly one new Compose file path.".into());
                        } else if editor.create {
                            let service = editor.service.trim().to_owned();
                            let image = editor.image.trim().to_owned();
                            editor.error = None;
                            // Once dispatched, a file creation must finish even if the view closes.
                            self.pending_create = Some(PendingRead::start(ui, engine, move |engine, _| {
                                create(engine, project, service, image)
                            }));
                        } else {
                            opened = Some(project);
                            dismiss = true;
                        }
                    }
                    dismiss |= ui.add_enabled(self.pending_create.is_none(), egui::Button::new("Cancel"))
                        .on_disabled_hover_text("Wait for Compose file creation to finish.")
                        .clicked();
                });
            });
        if dismiss {
            self.editor = None;
        }
        if let Some(project) = opened {
            self.open_project(ui, engine, project);
        }
    }
}

pub(super) fn blocked_request(
    stale: bool,
    pending: bool,
    busy: &'static str,
) -> Option<&'static str> {
    if stale {
        Some("Wait for the engine connection.")
    } else {
        pending.then_some(busy)
    }
}
