//! Review resource changes and recheck the target before dispatch.

use super::*;

impl Volumes {
    pub(super) fn confirm(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        blocked: bool,
    ) {
        let Some(form) = &mut self.form else { return };
        let title = if matches!(form, Form::Create(_)) {
            "Create Volume"
        } else {
            "Remove Volume"
        };
        let mut close = false;
        let mut submitted = None;
        page::dialog(ui.ctx(), "docker-volume-confirm", title)
            .show(ui.ctx(), |ui| {
                page::dialog_style(ui);
                ui.label(engine_name);
                match form {
                    Form::Create(name) => {
                        ui.label("Name");
                        ui.add(
                            egui::TextEdit::singleline(name)
                                .hint_text("application-data")
                                .char_limit(255),
                        );
                        ui.label("Driver: local");
                    }
                    Form::Remove(volume) => {
                        ui.label(RichText::new(&volume.name).strong());
                        ui.colored_label(
                            page::theme(ui).warning,
                            "Removing this volume permanently deletes its data.",
                        );
                        ui.label("Docker will recheck that no containers are attached.");
                    }
                }
                if let Some(error) = &self.form_error {
                    ui.colored_label(page::theme(ui).danger, error);
                }
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                    if ui
                        .add_enabled(!blocked, if matches!(form, Form::Create(_)) {
                            page::primary(ui, title)
                        } else {
                            egui::Button::new(title)
                        })
                        .on_disabled_hover_text(
                            "Wait for the engine connection and any volume job to finish.",
                        )
                        .clicked()
                    {
                        match submit(engine, queue, form) {
                            Ok(job) => {
                                submitted = Some(job);
                                close = true;
                            }
                            Err(error) => self.form_error = Some(error),
                        }
                    }
                });
            });
        if let Some(job) = submitted {
            self.records.push(Record {
                job,
                prior: JobState::Queued,
            });
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        if close {
            self.close_form();
        }
    }
}

fn submit(engine: &Engine, queue: &mut JobQueue, form: &Form) -> Result<Job, String> {
    let target = engine.clone();
    let preflight: Preflight;
    let arguments = match form {
        Form::Create(name) => {
            let name = name.trim();
            if !valid_name(name) {
                return Err("Use at least two letters, numbers, dots, underscores, or hyphens. Start with a letter or number.".into());
            }
            let expected = name.to_owned();
            preflight = Box::new(move || {
                let filter = format!("name={expected}");
                let output = target.read(
                    "volume",
                    &["ls", "--filter", &filter, "--format", "{{json .Name}}"],
                )?;
                if parse_json_lines(&output)?
                    .iter()
                    .any(|value| value.as_str() == Some(&expected))
                {
                    return Err(
                        "A volume with this exact name already exists on the selected engine."
                            .into(),
                    );
                }
                Ok(())
            });
            vec!["create", "--driver", "local", "--", name]
        }
        Form::Remove(volume) => {
            let expected = volume.clone();
            preflight = Box::new(move || {
                let current = inspect(target, &expected.name)?;
                if !same_identity(&current.volume, &expected) {
                    return Err("This volume changed. Inspect it again before removing it.".into());
                }
                if !current.attachments.is_empty() {
                    return Err(format!(
                        "Removal blocked: the volume is attached to {}.",
                        attachment_names(&current.attachments)
                    ));
                }
                Ok(())
            });
            vec!["rm", "--", &volume.name]
        }
    };
    let engine = match engine {
        Engine::Local(target) => JobEngine::Local(target),
        Engine::Remote(engine) => JobEngine::Ssh(engine),
    };
    queue
        .submit_checked(
            engine,
            "volume",
            &arguments,
            Duration::from_secs(90),
            super::super::jobs::JobOutput::Hidden,
            Some(preflight),
        )
        .map_err(|error| error.to_string())
}

pub(super) fn same_identity(current: &Details, expected: &Details) -> bool {
    current.name == expected.name
        && current.created == expected.created
        && current.driver == expected.driver
        && current.scope == expected.scope
        && current.mountpoint == expected.mountpoint
        && current.compose == expected.compose
}
