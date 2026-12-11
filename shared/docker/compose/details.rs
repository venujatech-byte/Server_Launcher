//! Draws the selected Compose project header and dispatches detail tabs.

use super::{editor::blocked_request, *};

impl Compose {
    pub(super) fn details(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        engine_name: &str,
        stale: bool,
    ) {
        page::panel(ui, |ui| {
            let Some(project) = self.selected.clone() else {
                ui.label("Open or select a Compose project to review it.");
                return;
            };
            ui.label(
                RichText::new(&project.name)
                    .text_style(egui::TextStyle::Heading)
                    .strong()
                    .color(page::theme(ui).text_primary),
            );
            ui.label(RichText::new(engine_name).color(page::theme(ui).text_muted));
            for file in &project.files {
                ui.add(egui::Label::new(RichText::new(file).color(page::theme(ui).text_muted)).truncate())
                    .on_hover_text(file);
            }
            self.actions.controls(
                ui,
                engine,
                &project,
                stale,
                self.review.as_ref().and_then(|review| review.as_ref().ok()?.effective_digest),
            );
            self.actions.show_status(ui, engine, &project);
            ui.horizontal_wrapped(|ui| {
                let blocked = blocked_request(stale, self.pending_review.is_some(), "A config review is running.");
                if ui.add_enabled(blocked.is_none(), egui::Button::new("Review config"))
                    .on_disabled_hover_text(blocked.unwrap_or_default()).clicked() {
                    let project = project.clone();
                    self.pending_review = Some(spawn(ui, engine, move |engine| review(engine, &project)));
                }
                let blocked = blocked_request(stale, self.pending_validation.is_some(), "Validation is running.");
                if ui.add_enabled(blocked.is_none(), egui::Button::new("Validate config"))
                    .on_disabled_hover_text(blocked.unwrap_or_default()).clicked() {
                    self.validation = None;
                    let project = project.clone();
                    self.pending_validation = Some(spawn(ui, engine, move |engine| {
                        capture(compose_query(&engine, project.docker(&engine, "config").arg("--quiet")),
                            "Compose could not validate the config. Check the YAML, required variables and related files.").map(|_| ())
                    }));
                }
                match &self.validation {
                    Some(Ok(())) => chip(ui, "Config valid", page::theme(ui).success),
                    Some(Err(error)) => { ui.colored_label(page::theme(ui).danger, error); }
                    None if self.pending_validation.is_some() => { ui.spinner(); }
                    None => {}
                }
            });
            ui.horizontal(|ui| {
                page::detail_tab(ui, &mut self.detail, Detail::Services, "Services");
                page::detail_tab(ui, &mut self.detail, Detail::Config, "Config");
                page::detail_tab(ui, &mut self.detail, Detail::Logs, "Logs");
            });
            if self.detail == Detail::Logs {
                tab_logs::render(ui, &mut self.logs, engine, project, stale);
                return;
            }
            self.logs.close();
            egui::ScrollArea::vertical()
                .id_salt("compose-details")
                .max_height(ui.available_height())
                .show(ui, |ui| match &self.review {
                    Some(Ok(review)) if self.detail == Detail::Config => tab_config::render(ui, review),
                    Some(Ok(review)) => tab_services::render(ui, review),
                    Some(Err(error)) => {
                        ui.colored_label(page::theme(ui).danger, error);
                    }
                    None => {
                        ui.spinner();
                    }
                });
        });
    }
}
