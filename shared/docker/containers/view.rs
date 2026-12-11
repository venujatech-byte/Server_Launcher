//! Draws the searchable container list and its row controls.

use crate::docker::page;
use egui::{Color32, RichText, Ui};
use super::{backend::public_summary, Containers, Filter};

impl Containers {
    pub(super) fn list(&mut self, ui: &mut Ui, stale: bool) -> Option<String> {
        let mut chosen = None;
        egui::Frame::none()
            .fill(page::theme(ui).bg_card)
            .rounding(12.0)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    page::search(ui, &mut self.search, "Search containers");
                    page::filter(ui, &mut self.filter, Filter::All, "All");
                    page::filter(ui, &mut self.filter, Filter::Running, "Running");
                    page::filter(ui, &mut self.filter, Filter::Stopped, "Stopped");
                });
                if let Some(error) = &self.inventory_error {
                    ui.colored_label(page::theme(ui).danger, error);
                }
                if self.rows.is_empty() {
                    if self.inventory.is_some() {
                        page::loading_rows(ui, "Loading containers…");
                    } else if self.inventory_error.is_none() {
                        ui.label("No containers on this engine.");
                    }
                    return;
                }
                if self.visible.update(&self.search, self.filter, &self.rows, |row, filter, search| {
                    let state = match filter {
                        Filter::All => true,
                        Filter::Running => row.state == "running",
                        Filter::Stopped => matches!(row.state.as_str(), "exited" | "dead" | "created"),
                    };
                    state && (search.is_empty()
                        || row.name.to_lowercase().contains(search)
                        || row.image.to_lowercase().contains(search)
                        || row.id.contains(search))
                }) {
                    self.public_visible = self.visible.rows.iter().any(|&index| public_summary(&self.rows[index].ports));
                }
                if self.visible.rows.is_empty() {
                    ui.label("No containers match these filters.");
                    return;
                }
                let p = page::theme(ui);
                let width = (ui.available_width() - 60.0).max(120.0);
                let show_ports = width >= 435.0;
                let show_image = width >= 290.0;
                let status_width = if width >= 290.0 { 94.0 } else { 76.0 };
                let name_width = width
                    * if show_ports {
                        0.30
                    } else if show_image {
                        0.43
                    } else {
                        0.58
                    };
                let image_width = if show_ports {
                    width * 0.25
                } else {
                    (width - name_width - status_width).max(65.0)
                };
                let ports_width = (width - name_width - status_width - image_width).max(70.0);
                let mut columns = vec![("CONTAINER", name_width), ("STATUS", status_width)];
                if show_image {
                    columns.push(("IMAGE", image_width));
                }
                if show_ports {
                    columns.push(("PORTS", ports_width));
                }
                page::table_header(ui, &columns);
                if self.public_visible {
                    ui.colored_label(
                        page::theme(ui).warning,
                        "Public bindings can bypass host firewall rules.",
                    );
                }
                let text_height = ui.text_style_height(&egui::TextStyle::Body)
                    + ui.text_style_height(&egui::TextStyle::Small)
                    + ui.spacing().item_spacing.y;
                let content_height = text_height.max(ui.spacing().interact_size.y).ceil();
                let row_height = content_height + 8.0;
                egui::ScrollArea::vertical()
                    .max_height(ui.available_height())
                    .show_rows(ui, row_height, self.visible.rows.len(), |ui, range| {
                        for index in range {
                            let row = &self.rows[self.visible.rows[index]];
                            let fill = if self.selected.as_deref() == Some(&row.id) {
                                page::theme(ui).bg_card_active
                            } else if index % 2 == 0 {
                                page::theme(ui).bg_subtle
                            } else {
                                page::theme(ui).bg_card
                            };
                            ui.push_id(&row.id, |ui| {
                                egui::Frame::none()
                                    .fill(fill)
                                    .rounding(6.0)
                                    .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.set_min_height(content_height);
                                        ui.horizontal(|ui| {
                                            page::column(ui, name_width, 0.0,
                                                |ui| {
                                                    let label = egui::Label::new(
                                                        RichText::new(&row.name).strong().color(p.text_primary),
                                                    )
                                                    .truncate()
                                                    .sense(egui::Sense::click());
                                                    if ui.add_enabled(!stale, label)
                                                        .on_disabled_hover_text("Wait for the engine connection.")
                                                        .on_hover_text(&row.name).clicked() {
                                                        chosen = Some(row.id.clone());
                                                    }
                                                    if !row.status.is_empty() {
                                                        ui.add(
                                                            egui::Label::new(RichText::new(&row.status).small().color(p.text_muted))
                                                                .truncate(),
                                                        );
                                                    }
                                                },
                                            );
                                            let color = match row.state.as_str() {
                                                "running" => p.success,
                                                "paused" | "restarting" => p.warning,
                                                _ => p.text_muted,
                                            };
                                            page::column(ui, status_width, 20.0,
                                                |ui| {
                                                    chip(ui, &format!("● {}", row.state), color);
                                                },
                                            );
                                            if show_image {
                                                cell(ui, &row.image, image_width, p.text_primary);
                                            }
                                            let public = public_summary(&row.ports);
                                            if show_ports {
                                                let ports = if public {
                                                    format!("Public · {}", row.ports)
                                                } else if row.ports.is_empty() {
                                                    "—".into()
                                                } else {
                                                    row.ports.clone()
                                                };
                                                cell(
                                                    ui,
                                                    &ports,
                                                    ports_width,
                                                    if public { p.warning } else { p.text_muted },
                                                );
                                            }
                                            ui.menu_button("⋯", |ui| {
                                                if !show_image {
                                                    ui.label(&row.image);
                                                }
                                                if !show_ports && !row.ports.is_empty() {
                                                    if public {
                                                        chip(ui, "Public", p.warning);
                                                    }
                                                    ui.label(&row.ports);
                                                }
                                                if ui.add_enabled(!stale, egui::Button::new("View overview"))
                                                    .on_disabled_hover_text("Wait for the engine connection.").clicked() {
                                                    chosen = Some(row.id.clone());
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

pub(in crate::docker) fn cell(ui: &mut Ui, text: &str, width: f32, color: Color32) {
    page::table_label(ui, width, egui::Label::new(RichText::new(text).color(color)))
    .on_hover_text(text);
}

pub(in crate::docker) fn chip(ui: &mut Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(color.gamma_multiply(0.16))
        .rounding(100.0)
        .inner_margin(egui::Margin::symmetric(6.0, 2.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).small().color(color));
        });
}
