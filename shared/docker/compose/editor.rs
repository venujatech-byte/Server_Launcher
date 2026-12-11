//! Open projects and create Compose files without overwriting an existing file.

use super::*;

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
            let temp =
                super::super::quote_posix(&format!("{directory}/.server-launcher-compose.XXXXXXXX"));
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
    pub(super) fn render_editor(&mut self, ui: &Ui, engine: &Engine, engine_name: &str, stale: bool) {
        let editor = self.editor.as_mut().expect("editor open");
        let mut dismiss = false;
        let mut opened = None;
        let title = if editor.create { "New Compose Project" } else { "Open Compose Project" };
        page::dialog(ui.ctx(), "compose-project-editor", title)
            .default_width(460.0)
            .show(ui.ctx(), |ui| {
                page::dialog_style(ui);
                ui.label(engine_name);
                field(ui, "Project name", "my-project", &mut editor.name);
                field(ui, "Project directory on this machine", "Absolute path", &mut editor.directory);
                ui.label(if editor.create { "New Compose file path" } else { "Compose files on this machine, one absolute path per line" });
                ui.add(egui::TextEdit::multiline(&mut editor.files).desired_width(420.0).desired_rows(2));
                if !editor.create && matches!(engine, Engine::Local(_)) && ui.button("Browse files").clicked() {
                    if let Some(files) = rfd::FileDialog::new().add_filter("Compose YAML", &["yaml", "yml"]).pick_files() {
                        if let Some(first) = files.first().and_then(|path| path.parent()) {
                            editor.directory = first.to_string_lossy().into_owned();
                        }
                        editor.files = files.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>().join("\n");
                    }
                }
                if editor.create {
                    field(ui, "Service name", "web", &mut editor.service);
                    field(ui, "Service image", "nginx:alpine", &mut editor.image);
                    ui.label(RichText::new("Creates one Compose file in an existing directory. Existing files are preserved.").color(page::theme(ui).text_muted));
                }
                if let Some(error) = &editor.error { ui.colored_label(page::theme(ui).danger, error); }
                if self.pending_create.is_some() { ui.spinner(); }
                ui.horizontal(|ui| {
                    if ui.add_enabled(self.pending_create.is_none(), egui::Button::new("Cancel")).clicked() { dismiss = true; }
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
                            self.pending_create = Some(spawn(ui, engine, move |engine| create(engine, project, service, image)));
                        } else {
                            opened = Some(project);
                            dismiss = true;
                        }
                    }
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

pub(super) fn blocked_request(stale: bool, pending: bool, busy: &'static str) -> Option<&'static str> {
    if stale {
        Some("Wait for the engine connection.")
    } else {
        pending.then_some(busy)
    }
}

fn field(ui: &mut Ui, name: &str, hint: &str, value: &mut String) {
    ui.label(name);
    ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(hint)
            .desired_width(420.0),
    );
}
