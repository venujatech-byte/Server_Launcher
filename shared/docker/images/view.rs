//! Draws the searchable image list and shared image panels.

use crate::docker::{containers::{cell, chip}, page};
use egui::{RichText, Ui};
use super::{matches_key, Filter, Images, Tab};

impl Images {
    pub(super) fn list(&mut self, ui: &mut Ui) -> Option<(String, String, String)> {
        let mut chosen = None;
        panel(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                page::search(ui, &mut self.query, "Search images");
                page::filter(ui, &mut self.filter, Filter::All, "All");
                page::filter(ui, &mut self.filter, Filter::InUse, "In use");
                page::filter(ui, &mut self.filter, Filter::Unused, "Unused");
            });
            if let Some(error) = &self.error {
                ui.colored_label(page::theme(ui).danger, error);
            }
            let Some(inventory) = &self.current else {
                if self.pending.is_some() {
                    ui.spinner();
                }
                return;
            };
            if inventory.images.is_empty() {
                ui.label("No images on this engine.");
                return;
            }
            if inventory.dependents.is_none() {
                ui.colored_label(
                    page::theme(ui).warning,
                    "The engine could not verify which images are in use.",
                );
            }
            let width = (ui.available_width() - 118.0).max(0.0);
            let widths = [width * 0.55, width * 0.21, width * 0.24];
            page::table_header(ui, &[
                ("REPOSITORY", widths[0]),
                ("TAG", widths[1]),
                ("SIZE", widths[2]),
                ("IN USE", 62.0),
            ]);
            self.visible.update(&self.query, self.filter, &inventory.images, |image, filter, search| {
                let used = inventory.dependents.as_ref().map(|deps| deps.contains_key(&image.id));
                (filter != Filter::InUse || used == Some(true))
                    && (filter != Filter::Unused || used == Some(false))
                    && (search.is_empty() || format!("{}:{} {}", image.repository, image.tag, image.id)
                        .to_lowercase().contains(search))
            });
            if self.visible.rows.is_empty() {
                ui.label("No images match these filters.");
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt("docker-image-list")
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    for (visible, &index) in self.visible.rows.iter().enumerate() {
                        let image = &inventory.images[index];
                        let used = inventory.dependents.as_ref().map(|deps| deps.contains_key(&image.id));
                        let selected = self
                            .selected
                            .as_ref()
                            .is_some_and(|key| matches_key(image, key));
                        let fill = if selected {
                            page::theme(ui).bg_card_active
                        } else if visible % 2 == 0 {
                            page::theme(ui).bg_subtle
                        } else {
                            page::theme(ui).bg_card
                        };
                        ui.push_id((&image.id, &image.repository, &image.tag), |ui| {
                            egui::Frame::none()
                                .fill(fill)
                                .rounding(6.0)
                                .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        let name = egui::Label::new(
                                            RichText::new(&image.repository)
                                                .strong()
                                                .color(page::theme(ui).text_primary),
                                        )
                                        .truncate()
                                        .halign(egui::Align::Min)
                                        .sense(egui::Sense::click());
                                        if page::table_label(ui, widths[0], name)
                                            .on_hover_text(&image.repository)
                                            .clicked()
                                        {
                                            chosen = Some((
                                                image.id.clone(),
                                                image.repository.clone(),
                                                image.tag.clone(),
                                            ));
                                        }
                                        cell(ui, &image.tag, widths[1], page::theme(ui).text_primary);
                                        let size =
                                            crate::docker::parse_formatted_bytes(image.size.as_str());
                                        cell(
                                            ui,
                                            if size.value.is_some() {
                                                &size.raw
                                            } else {
                                                "Unavailable"
                                            },
                                            widths[2],
                                            page::theme(ui).text_primary,
                                        );
                                        page::column(ui, 62.0, 20.0,
                                            |ui| match used {
                                                Some(true) => chip(ui, "● Yes", page::theme(ui).success),
                                                Some(false) => chip(ui, "No", page::theme(ui).text_muted),
                                                None => chip(ui, "Unknown", page::theme(ui).warning),
                                            },
                                        );
                                        ui.menu_button("⋯", |ui| {
                                            if ui.button("View overview").clicked() {
                                                self.tab = Tab::Overview;
                                                chosen = Some((
                                                    image.id.clone(),
                                                    image.repository.clone(),
                                                    image.tag.clone(),
                                                ));
                                                ui.close_menu();
                                            }
                                        });
                                    });
                                });
                        });
                    }
                });
        });
        chosen
    }
}

pub(super) fn panel(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    egui::Frame::none()
        .fill(page::theme(ui).bg_card)
        .rounding(12.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui);
        });
}

pub(super) fn tile(ui: &mut Ui, label: &str, value: &str) {
    egui::Frame::none()
        .fill(page::theme(ui).bg_subtle)
        .rounding(7.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(label).color(page::theme(ui).text_muted));
            ui.add(egui::Label::new(value).truncate()).on_hover_text(value);
        });
}
