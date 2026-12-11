//! Draws the searchable image list and shared image panels.

use super::{matches_key, Filter, Images, Tab};
use crate::docker::{
    containers::{cell, chip},
    page,
};
use egui::{RichText, Ui};

impl Images {
    pub(super) fn list(&mut self, ui: &mut Ui, stale: bool) -> Option<(String, String, String)> {
        let mut chosen = None;
        page::panel(ui, |ui| {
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
                    page::loading_rows(ui, "Loading images…");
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
            let show_size = ui.available_width() >= 290.0;
            let spaces = if show_size { 4.0 } else { 3.0 };
            let in_use_width = 62.0;
            let menu_width = 30.0;
            let width = (ui.available_width()
                - 12.0
                - in_use_width
                - menu_width
                - spaces * ui.spacing().item_spacing.x)
                .max(0.0);
            let tag_width = width * if show_size { 0.21 } else { 0.31 };
            let size_width = if show_size { width * 0.24 } else { 0.0 };
            let repo_width = width - tag_width - size_width;
            let mut columns = vec![("REPOSITORY", repo_width), ("TAG", tag_width)];
            if show_size {
                columns.push(("SIZE", size_width));
            }
            columns.push(("IN USE", in_use_width));
            page::table_header(ui, &columns);
            self.visible.update(
                &self.query,
                self.filter,
                &inventory.images,
                |image, filter, search| {
                    let used = inventory
                        .dependents
                        .as_ref()
                        .map(|deps| deps.contains_key(&image.id));
                    (filter != Filter::InUse || used == Some(true))
                        && (filter != Filter::Unused || used == Some(false))
                        && (search.is_empty()
                            || format!("{}:{} {}", image.repository, image.tag, image.id)
                                .to_lowercase()
                                .contains(search))
                },
            );
            if self.visible.rows.is_empty() {
                ui.label("No images match these filters.");
                return;
            }
            let row_content = ui.spacing().interact_size.y.max(27.0);
            egui::ScrollArea::vertical()
                .id_salt("docker-image-list")
                .max_height(ui.available_height())
                .show_rows(
                    ui,
                    row_content + 8.0,
                    self.visible.rows.len(),
                    |ui, range| {
                        for visible in range {
                            let image = &inventory.images[self.visible.rows[visible]];
                            let used = inventory
                                .dependents
                                .as_ref()
                                .map(|deps| deps.contains_key(&image.id));
                            let selected = self
                                .selected
                                .as_ref()
                                .is_some_and(|key| matches_key(image, key));
                            if page::table_row(
                                ui,
                                (&image.id, &image.repository, &image.tag),
                                &image.repository,
                                visible,
                                selected,
                                !stale,
                                row_content,
                                |ui| {
                                    let p = page::theme(ui);
                                    page::column(ui, repo_width, 20.0, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.colored_label(p.info, crate::lucide::BOX);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&image.repository).strong(),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(&image.repository);
                                        });
                                    });
                                    page::column(ui, tag_width, 20.0, |ui| {
                                        if image.tag.len() < 12 && tag_width >= 44.0 {
                                            chip(ui, &image.tag, p.text_secondary);
                                        } else {
                                            cell(ui, &image.tag, tag_width, p.text_secondary);
                                        }
                                    });
                                    let size =
                                        crate::docker::parse_formatted_bytes(image.size.as_str());
                                    let size = if size.value.is_some() {
                                        &size.raw
                                    } else {
                                        "Unavailable"
                                    };
                                    if show_size {
                                        cell(ui, size, size_width, page::theme(ui).text_primary);
                                    }
                                    page::column(ui, in_use_width, 20.0, |ui| match used {
                                        Some(true) => page::status_dot(ui, "Yes", p.success, true),
                                        Some(false) => {
                                            page::status_dot(ui, "No", p.text_muted, false)
                                        }
                                        None => chip(ui, "Unknown", page::theme(ui).warning),
                                    });
                                    page::row_menu(ui, |ui| {
                                        if !show_size {
                                            ui.label(format!("Size: {size}"));
                                        }
                                        if ui
                                            .add_enabled(!stale, egui::Button::new("View overview"))
                                            .on_disabled_hover_text(
                                                "Wait for the engine connection.",
                                            )
                                            .clicked()
                                        {
                                            self.tab = Tab::Overview;
                                            chosen = Some((
                                                image.id.clone(),
                                                image.repository.clone(),
                                                image.tag.clone(),
                                            ));
                                            ui.close_menu();
                                        }
                                    });
                                },
                            ) {
                                chosen = Some((
                                    image.id.clone(),
                                    image.repository.clone(),
                                    image.tag.clone(),
                                ));
                            }
                        }
                    },
                );
        });
        chosen
    }
}

pub(super) fn tile(ui: &mut Ui, label: &str, value: &str) {
    egui::Frame::none()
        .fill(page::theme(ui).bg_subtle)
        .rounding(7.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(label).color(page::theme(ui).text_muted));
            ui.add(egui::Label::new(value).truncate())
                .on_hover_text(value);
        });
}
