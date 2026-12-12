//! Draws the searchable container list and its row controls.

use super::{
    backend::{port_scope, public_summary},
    chip,
    lifecycle_backend::{actions, Action},
    Containers, DetailTab, Filter, RowAction,
};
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
    pub(super) fn list(
        &mut self,
        ui: &mut Ui,
        stale: bool,
        busy: bool,
        remote: bool,
    ) -> Option<(String, RowAction)> {
        let mut chosen = None;
        egui::Frame::none()
            .fill(page::theme(ui).bg_card)
            .rounding(12.0)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        for (filter, label, count) in [
                            (Filter::Stopped, "Stopped", self.stopped_count),
                            (Filter::Running, "Running", self.running_count),
                            (Filter::All, "All", self.rows.len()),
                        ] {
                            let caption =
                                if self.count().is_some() && ui.max_rect().width() >= 390.0 {
                                    format!("{label}  {count}")
                                } else {
                                    label.into()
                                };
                            page::filter(ui, &mut self.filter, filter, &caption);
                        }
                        crate::docker::ui_kit::search_field(
                            ui,
                            &mut self.search,
                            "Search by name, image or port",
                            ui.available_width(),
                        );
                    },
                );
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
                            Filter::Stopped => row.is_stopped(),
                        };
                        state
                            && (search.is_empty()
                                || row.name.to_lowercase().contains(search)
                                || row.image.to_lowercase().contains(search)
                                || row.id.contains(search)
                                || row.ports.to_ascii_lowercase().contains(search))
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
                let label_height = ui.text_style_height(&egui::TextStyle::Body);
                let small_height = ui.text_style_height(&egui::TextStyle::Small);
                let two_lines = (label_height + small_height + 2.0).ceil();
                let content_height = (two_lines + 6.0).max(ui.spacing().interact_size.y);
                let row_height = content_height + 8.0;
                let footer_height = if self.public_visible { 48.0 } else { 24.0 };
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
                                    let name_height = if row.status.is_empty() {
                                        label_height
                                    } else {
                                        two_lines
                                    };
                                    page::column(ui, name_width, name_height, |ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&row.name)
                                                    .strong()
                                                    .color(p.text_primary),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&row.name);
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
                                        page::column(ui, status_width, small_height + 4.0, |ui| {
                                            let state = match row.state.as_str() {
                                                "running" => "Running",
                                                "exited" | "dead" | "created" => "Stopped",
                                                "paused" => "Paused",
                                                "restarting" => "Restarting",
                                                state => state,
                                            };
                                            let dot =
                                                if row.state == "running" { "●" } else { "○" };
                                            chip(ui, &format!("{dot} {state}"), color);
                                        });
                                    }
                                    if image_width > 0.0 {
                                        page::cell(ui, &row.image, image_width, p.text_primary);
                                    }
                                    let public = public_summary(&row.ports);
                                    if ports_width > 0.0 {
                                        let ports = if row.ports.is_empty() {
                                            "—".into()
                                        } else {
                                            row.ports
                                                .split(", ")
                                                .map(|port| {
                                                    if let Some((host, container)) =
                                                        port.split_once("->")
                                                    {
                                                        format!(
                                                            "{host} → {}",
                                                            container
                                                                .strip_suffix("/tcp")
                                                                .unwrap_or(container)
                                                        )
                                                    } else {
                                                        port.to_owned()
                                                    }
                                                })
                                                .collect::<Vec<_>>()
                                                .join(", ")
                                        };
                                        let color = if public { p.warning } else { p.text_primary };
                                        let label = port_scope(&row.ports, public);
                                        let ports_height = if label.is_some() {
                                            two_lines
                                        } else {
                                            label_height
                                        };
                                        page::column(ui, ports_width, ports_height, |ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&ports).monospace().color(color),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(&row.ports);
                                            if let Some(label) = label {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(label).small().color(
                                                            if public {
                                                                p.warning
                                                            } else {
                                                                p.text_muted
                                                            },
                                                        ),
                                                    )
                                                    .truncate(),
                                                );
                                            }
                                        });
                                    }
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(
                                            ui.available_width(),
                                            ui.spacing().interact_size.y,
                                        ),
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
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
                                                let mut item =
                                                    |ui: &mut Ui, label, action, enabled| {
                                                        if ui
                                                            .add_enabled(
                                                                enabled,
                                                                egui::Button::new(label),
                                                            )
                                                            .clicked()
                                                        {
                                                            chosen = Some((row.id.clone(), action));
                                                            ui.close_menu();
                                                        }
                                                    };
                                                item(
                                                    ui,
                                                    "Show details",
                                                    RowAction::Show(DetailTab::Overview),
                                                    !stale,
                                                );
                                                item(
                                                    ui,
                                                    "Show logs",
                                                    RowAction::Show(DetailTab::Logs),
                                                    !stale,
                                                );
                                                let available = actions(&row.state)
                                                    .iter()
                                                    .copied()
                                                    .filter(|action| {
                                                        !matches!(
                                                            action,
                                                            Action::Rename | Action::Remove
                                                        )
                                                    });
                                                if available.clone().next().is_some() {
                                                    ui.add_space(4.0);
                                                }
                                                for action in available {
                                                    item(
                                                        ui,
                                                        action.label(),
                                                        RowAction::Review(action),
                                                        !stale
                                                            && !busy
                                                            && self.inventory_error.is_none(),
                                                    );
                                                }
                                                if remote
                                                    && ui
                                                        .add_enabled(
                                                            !stale && row.state == "running",
                                                            egui::Button::new("Open container terminal"),
                                                        )
                                                        .on_hover_text("Open a shell inside this container over SSH")
                                                        .on_disabled_hover_text("A running container and active engine connection are required.")
                                                        .clicked()
                                                {
                                                    chosen = Some((row.id.clone(), RowAction::SshTerminal));
                                                    ui.close_menu();
                                                }
                                            });
                                        },
                                    );
                                },
                            ) {
                                chosen =
                                    Some((row.id.clone(), RowAction::Show(DetailTab::Overview)));
                            }
                        }
                    });
                let visible = self.visible.rows.len();
                let total = self.rows.len();
                let summary = if visible != total {
                    format!("Showing {visible} of {total} containers")
                } else if visible == 1 {
                    "1 container".to_owned()
                } else if self.running_count == total {
                    format!("{total} containers, all running")
                } else {
                    format!("{total} containers")
                };
                ui.label(RichText::new(summary).small().color(p.text_muted));
                if self.public_visible {
                    ui.label(
                        RichText::new("Public bindings can bypass host firewall rules.")
                            .small()
                            .color(p.warning),
                    );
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

#[cfg(test)]
#[test]
fn container_cells_center_single_and_two_line_values() {
    egui::__run_test_ui(|ui| {
        page::match_widgets(ui);
        let body = ui.text_style_height(&egui::TextStyle::Body);
        let small = ui.text_style_height(&egui::TextStyle::Small);
        let two_lines = (body + small + 2.0).ceil();
        page::table_row(
            ui,
            "test",
            "Container",
            0,
            false,
            true,
            two_lines + 6.0,
            |ui| {
                let middle = ui.available_rect_before_wrap().center().y;
                let text = page::column(ui, 100.0, two_lines, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let name = ui.label("Container").rect;
                    let uptime = ui.small("Up 3 days").rect;
                    name.union(uptime)
                });
                let image = page::table_label(ui, 100.0, egui::Label::new("Image"));
                assert!((text.center().y - middle).abs() <= 1.0);
                assert!((image.rect.center().y - middle).abs() <= 1.0);
            },
        );
    });
}
