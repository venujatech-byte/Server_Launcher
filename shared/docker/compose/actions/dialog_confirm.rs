//! Draws the Compose project confirmation and the reviewed mutation scope.

use super::*;

impl Actions {
    pub fn show_confirm(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        stale: bool,
    ) {
        let Some(confirm) = &mut self.confirm else {
            return;
        };
        if let Some(result) = poll(&mut confirm.check) {
            confirm.result = Some(result);
        }
        let mut dismiss = false;
        let mut queued = None;
        egui::Window::new(format!("{} Compose Project", confirm.action.label()))
            .id(egui::Id::new("compose-action-confirm")).collapsible(false).default_width(400.0)
            .show(ui.ctx(), |ui| {
                crate::docker::page::match_widgets(ui);
                ui.label(RichText::new(&confirm.project.name).strong());
                ui.label(engine_name);
                ui.label(&confirm.project.directory);
                for file in &confirm.project.files { ui.label(file); }
                let allowed = match &confirm.result {
                    Some(Ok(resources)) => {
                        list_resource(ui, "Containers", resources.containers.iter().map(|row| row.name.trim_start_matches('/')));
                        if confirm.action == Action::Down || resources.needs_reuse() {
                            list_resource(ui, "Named volumes", resources.volumes.iter().map(String::as_str));
                            list_resource(ui, "Networks", resources.networks.iter().map(String::as_str));
                        }
                        if confirm.action == Action::Down && !resources.containers.is_empty() {
                            dialog_down::render(ui, &mut confirm.options);
                        }
                        if confirm.action == Action::Up && resources.needs_reuse() {
                            dialog_up::render(ui, &mut confirm.options);
                        }
                        if confirm.action.needs_containers() && resources.containers.is_empty() {
                            ui.label("No verified containers belong to this project.");
                            false
                        } else {
                            confirm.action != Action::Up || !resources.needs_reuse() || confirm.options.reuse
                        }
                    }
                    Some(Err(error)) => {
                        ui.colored_label(page::theme(ui).danger, error);
                        false
                    }
                    None => {
                        ui.spinner();
                        ui.label("Checking project identity…");
                        false
                    }
                };
                if let Some(error) = &confirm.error { ui.colored_label(page::theme(ui).danger, error); }
                if stale { ui.colored_label(page::theme(ui).warning, "Wait for the engine connection."); }
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() { dismiss = true; }
                    if ui.add_enabled(allowed && !stale, egui::Button::new(confirm.action.label()))
                        .on_disabled_hover_text("Confirm the project identity and wait for the engine connection.").clicked() {
                        match enqueue(engine, queue, confirm) {
                            Ok(job) => { queued = Some(job); dismiss = true; }
                            Err(error) => confirm.error = Some(error),
                        }
                    }
                });
            });
        if let Some(job) = queued {
            self.records.push(Record {
                project: confirm.project.clone(),
                job,
                prior: JobState::Queued,
            });
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        if dismiss {
            self.close();
        }
    }
}

fn list_resource<'a>(ui: &mut Ui, label: &str, names: impl Iterator<Item = &'a str>) {
    let names = names.collect::<Vec<_>>();
    if !names.is_empty() {
        ui.label(format!("{label}: {}", names.join(", ")));
    }
}
