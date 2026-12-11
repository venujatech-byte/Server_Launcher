//! Draws the selected image header and dispatches its detail tabs.

use super::{backend, tab_history, tab_layers, tab_overview, Images, Tab};
use crate::docker::{image_actions, page, ui_kit::requests::Read, Engine};
use egui::{RichText, Ui};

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
            if !stale && self.inspect.is_none() && self.inspect_pending.is_none() {
                let id = id.clone();
                self.inspect_pending = Some(Read::start(ui, engine, move |engine, cancel| {
                    backend::validate_id(&id)?;
                    engine.inspect_with_cancel("image", &id, Some(cancel))
                }));
            }
            let dependents = self
                .current
                .as_ref()
                .and_then(|inventory| inventory.dependents.as_ref())
                .map(|deps| deps.get(id).map_or(&[][..], Vec::as_slice));
            let blocked = stale || self.error.is_some();
            let view = image_actions::Selection {
                id,
                repository: repo,
                tag,
                inspect: self
                    .inspect
                    .as_ref()
                    .and_then(|result| result.as_ref().ok()),
                dependents,
            };
            page::detail_header(
                ui,
                |ui| {
                    let title = format!("{repo}:{tag}");
                    ui.add(egui::Label::new(RichText::new(&title).heading().strong()).truncate())
                        .on_hover_text(title);
                    let p = page::theme(ui);
                    crate::docker::containers::chip(ui, "Image", p.info);
                },
                |ui| {
                    actions.create_button(ui, &view, blocked);
                },
            );
            actions.controls(ui, view, blocked);
            ui.horizontal_wrapped(|ui| {
                page::detail_tab(ui, &mut self.tab, Tab::Overview, "Overview");
                page::detail_tab(ui, &mut self.tab, Tab::Layers, "Layers");
                page::detail_tab(ui, &mut self.tab, Tab::History, "History");
            });
            if self.tab != Tab::History {
                self.history_pending = None;
            } else if !stale && self.history.is_none() && self.history_pending.is_none() {
                let id = id.clone();
                self.history_pending = Some(Read::start(ui, engine, move |engine, cancel| {
                    backend::history(&engine, &id, cancel)
                }));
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
                        Some(Ok(info)) => tab_overview::render(ui, id, info, dependents, repo, tag),
                        Some(Err(error)) => {
                            ui.colored_label(page::theme(ui).danger, error);
                        }
                        None if stale => {
                            ui.label("Wait for the engine connection to inspect this image.");
                        }
                        None => {
                            ui.spinner();
                        }
                    },
                });
        });
    }
}
