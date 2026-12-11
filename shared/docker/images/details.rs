//! Draws the selected image header and dispatches its detail tabs.

use crate::docker::{containers::spawn, image_actions, page, Engine};
use egui::{RichText, Ui};
use super::{backend, tab_history, tab_layers, tab_overview, Images, Tab};

impl Images {
    pub(super) fn details(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        actions: &mut image_actions::ImageActions,
        stale: bool,
    ) {
        page::panel(ui, |ui| {
            let Some((id, repo, tag)) = &self.selected else {
                ui.label("Select an image to inspect it.");
                return;
            };
            ui.label(
                RichText::new(format!("{repo}:{tag}"))
                    .text_style(egui::TextStyle::Heading)
                    .strong()
                    .color(page::theme(ui).text_primary),
            );
            let dependents = self
                .current
                .as_ref()
                .and_then(|inventory| inventory.dependents.as_ref())
                .map(|deps| deps.get(id).map_or(&[][..], Vec::as_slice));
            actions.controls(
                ui,
                image_actions::Selection {
                    id,
                    repository: repo,
                    tag,
                    inspect: self
                        .inspect
                        .as_ref()
                        .and_then(|result| result.as_ref().ok()),
                    dependents,
                },
                stale || self.error.is_some(),
            );
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Overview, "Overview");
                ui.selectable_value(&mut self.tab, Tab::Layers, "Layers");
                ui.selectable_value(&mut self.tab, Tab::History, "History");
            });
            if !stale && self.tab == Tab::History && self.history.is_none() && self.history_pending.is_none() {
                let id = id.clone();
                self.history_pending = Some(spawn(ui, engine, move |engine| backend::history(&engine, &id)));
            }

            egui::ScrollArea::vertical()
                .id_salt("docker-image-details")
                .max_height(ui.available_height())
                .show(ui, |ui| match self.tab {
                    Tab::History if stale && self.history.is_none() => {
                        ui.label("Wait for the engine connection to read image history.");
                    }
                    Tab::History => tab_history::render(ui, self.history.as_ref()),
                    Tab::Overview | Tab::Layers => match &self.inspect {
                        Some(Ok(info)) if self.tab == Tab::Layers => tab_layers::render(ui, info),
                        Some(Ok(info)) => tab_overview::render(ui, id, info),
                        Some(Err(error)) => {
                            ui.colored_label(page::theme(ui).danger, error);
                        }
                        None => {
                            ui.spinner();
                        }
                    },
                });
        });
    }
}
