//! Draws the searchable container list and its row controls.

use super::{backend::public_summary, cell, chip, Containers, Filter};
use crate::docker::page;
use egui::{RichText, Ui};

fn columns(available: f32, spacing: f32) -> [f32; 4] {
    // Leave room for row padding, the scroll bar, and the menu button.
    let width = (available - 56.0 - spacing).max(0.0);
    let status = if width >= 290.0 {
        94.0
    } else if width >= 160.0 {
        76.0
    } else {
        0.0
    };
    let image = if width >= 290.0 { width * 0.25 } else { 0.0 };
    let ports = if width >= 435.0 { width * 0.28 } else { 0.0 };
    let name = width
        - [status, image, ports]
            .into_iter()
            .filter(|width| *width > 0.0)
            .map(|width| width + spacing)
            .sum::<f32>();
    [name.max(0.0), status, image, ports]
}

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
                if self.visible.update(
                    &self.search,
                    self.filter,
                    &self.rows,
                    |row, filter, search| {
                        let state = match filter {
                            Filter::All => true,
                            Filter::Running => row.state == "running",
                            Filter::Stopped => {
                                matches!(row.state.as_str(), "exited" | "dead" | "created")
                            }
                        };
                        state
                            && (search.is_empty()
                                || row.name.to_lowercase().contains(search)
                                || row.image.to_lowercase().contains(search)
                                || row.id.contains(search))
                    },
                ) {
                    self.public_visible = self
                        .visible
                        .rows
                        .iter()
                        .any(|&index| public_summary(&self.rows[index].ports));
                }
                if self.visible.rows.is_empty() {
                    ui.label("No containers match these filters.");
                    return;
                }
                let p = page::theme(ui);
                let widths = columns(ui.available_width(), ui.spacing().item_spacing.x);
                let [name_width, status_width, image_width, ports_width] = widths;
                let column_count = 1 + widths[1..].iter().filter(|width| **width > 0.0).count();
                let headers = [
                    ("CONTAINER", name_width),
                    ("STATUS", status_width),
                    ("IMAGE", image_width),
                    ("PORTS", ports_width),
                ];
                page::table_header(ui, &headers[..column_count]);
                let text_height = ui.text_style_height(&egui::TextStyle::Body)
                    + ui.text_style_height(&egui::TextStyle::Small)
                    + ui.spacing().item_spacing.y;
                let content_height = text_height.max(ui.spacing().interact_size.y).ceil();
                let row_height = content_height + 8.0;
                let footer_height = if self.public_visible { 30.0 } else { 0.0 };
                egui::ScrollArea::vertical()
                    .max_height((ui.available_height() - footer_height).max(0.0))
                    .show_rows(ui, row_height, self.visible.rows.len(), |ui, range| {
                        for index in range {
                            let row = &self.rows[self.visible.rows[index]];
                            if page::table_row(
                                ui,
                                &row.id,
                                &row.name,
                                index,
                                self.selected.as_deref() == Some(&row.id),
                                !stale,
                                content_height,
                                |ui| {
                                    page::column(ui, name_width, 0.0, |ui| {
                                        let label = egui::Label::new(
                                            RichText::new(&row.name).strong().color(p.text_primary),
                                        )
                                        .truncate();
                                        ui.add(label).on_hover_text(&row.name);
                                        if !row.status.is_empty() {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&row.status)
                                                        .small()
                                                        .color(p.text_muted),
                                                )
                                                .truncate(),
                                            );
                                        }
                                    });
                                    let color = match row.state.as_str() {
                                        "running" => p.success,
                                        "paused" | "restarting" => p.warning,
                                        _ => p.text_muted,
                                    };
                                    if status_width > 0.0 {
                                        page::column(ui, status_width, 20.0, |ui| {
                                            let state = match row.state.as_str() {
                                                "running" => "Running",
                                                "exited" | "dead" | "created" => "Stopped",
                                                "paused" => "Paused",
                                                "restarting" => "Restarting",
                                                state => state,
                                            };
                                            page::status_dot(
                                                ui,
                                                state,
                                                color,
                                                row.state == "running",
                                            );
                                        });
                                    }
                                    if image_width > 0.0 {
                                        cell(ui, &row.image, image_width, p.text_primary);
                                    }
                                    let public = public_summary(&row.ports);
                                    if ports_width > 0.0 {
                                        let ports = if row.ports.is_empty() {
                                            "—".into()
                                        } else {
                                            row.ports.split(", ").map(|port| {
                                                    if let Some((host, container)) = port.split_once("->") {
                                                        format!("{host} → {}", container.strip_suffix("/tcp").unwrap_or(container))
                                                    } else {
                                                        port.to_owned()
                                                    }
                                                }).collect::<Vec<_>>().join(", ")
                                        };
                                        let badge_width = if public && ports_width >= 120.0 {
                                            47.0
                                        } else {
                                            0.0
                                        };
                                        let color =
                                            if public { p.warning } else { p.text_secondary };
                                        page::column(ui, ports_width, 20.0, |ui| {
                                            ui.horizontal(|ui| {
                                                let gap = if badge_width > 0.0 {
                                                    ui.spacing().item_spacing.x
                                                } else {
                                                    0.0
                                                };
                                                page::table_label(
                                                    ui,
                                                    (ports_width - badge_width - gap).max(0.0),
                                                    egui::Label::new(
                                                        RichText::new(&ports)
                                                            .monospace()
                                                            .color(color),
                                                    ),
                                                )
                                                .on_hover_text(&row.ports);
                                                if badge_width > 0.0 {
                                                    chip(ui, "Public", p.warning);
                                                }
                                            });
                                        });
                                    }
                                    page::row_menu(ui, |ui| {
                                        if status_width == 0.0 {
                                            chip(ui, &format!("● {}", row.state), color);
                                        }
                                        if image_width == 0.0 {
                                            ui.label(&row.image);
                                        }
                                        if ports_width == 0.0 && !row.ports.is_empty() {
                                            if public {
                                                chip(ui, "Public", p.warning);
                                            }
                                            ui.label(&row.ports);
                                        }
                                        if ui
                                            .add_enabled(!stale, egui::Button::new("View overview"))
                                            .on_disabled_hover_text(
                                                "Wait for the engine connection.",
                                            )
                                            .clicked()
                                        {
                                            chosen = Some(row.id.clone());
                                            ui.close_menu();
                                        }
                                    });
                                },
                            ) {
                                chosen = Some(row.id.clone());
                            }
                        }
                    });
                if self.public_visible {
                    ui.label(RichText::new("Public bindings can bypass host firewall rules.").small().color(p.warning));
                }
            });
        chosen
    }
}

#[cfg(test)]
#[test]
fn container_columns_reserve_room_for_the_menu() {
    for available in [160.0, 224.0, 353.0, 354.0, 498.0, 499.0, 620.0] {
        let columns = columns(available, 8.0);
        let used = columns.iter().filter(|width| **width > 0.0).count();
        assert!(columns.iter().sum::<f32>() + used as f32 * 8.0 + 56.0 <= available + 0.01);
        assert!(columns[0] >= 72.0);
    }
}
