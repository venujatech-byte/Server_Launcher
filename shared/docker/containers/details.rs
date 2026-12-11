//! Draws the selected container header and dispatches its detail tabs.

use super::{Containers, DetailTab};
use crate::docker::{jobs, lifecycle, page, Engine};
use egui::{RichText, Ui};

impl Containers {
    pub(super) fn details(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        lifecycle: &mut lifecycle::Lifecycle,
        queue: &mut jobs::JobQueue,
        engine_name: &str,
        stale: bool,
    ) {
        egui::Frame::none()
            .fill(page::theme(ui).bg_card)
            .rounding(12.0)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let p = page::theme(ui);
                let info = self.overview.as_ref().and_then(|value| value.as_ref().ok());
                let blocked = stale || self.inventory_error.is_some();
                if let Some(info) = info {
                    let name = info["Name"]
                        .as_str()
                        .unwrap_or_default()
                        .trim_start_matches('/');
                    let state = info["State"]["Status"].as_str().unwrap_or("Unavailable");
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            let (status, color) = match state {
                                "running" => ("● Running", p.success),
                                "paused" => ("● Paused", p.warning),
                                "restarting" => ("● Restarting", p.warning),
                                "exited" | "dead" | "created" => ("○ Stopped", p.text_muted),
                                _ => (state, p.text_muted),
                            };
                            if let Some(id) = info["Id"].as_str().filter(|id| !id.is_empty()) {
                                let short = id.get(..12).unwrap_or(id);
                                let caption = if ui.available_width() >= 280.0 {
                                    format!("{short}  {}", crate::lucide::COPY)
                                } else {
                                    crate::lucide::COPY.to_owned()
                                };
                                if ui
                                    .button(RichText::new(caption).monospace())
                                    .on_hover_text(format!("Copy container ID: {id}"))
                                    .clicked()
                                {
                                    ui.ctx().copy_text(id.to_owned());
                                }
                            }
                            super::chip(ui, status, color);
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(RichText::new(name).heading().strong())
                                            .truncate(),
                                    )
                                    .on_hover_text(name);
                                },
                            );
                        },
                    );
                }
                if self.selected.is_none() {
                    ui.colored_label(p.text_muted, "Select a container to see its details.");
                    return;
                }
                let mut tabs = |ui: &mut Ui| {
                    page::detail_tab(ui, &mut self.tab, DetailTab::Overview, "Overview");
                    page::detail_tab(ui, &mut self.tab, DetailTab::Logs, "Logs");
                    page::detail_tab(ui, &mut self.tab, DetailTab::Stats, "Stats");
                    page::detail_tab(ui, &mut self.tab, DetailTab::Exec, "Exec");
                };
                let actions = |ui: &mut Ui, lifecycle: &mut lifecycle::Lifecycle| {
                    if let Some(info) = info.filter(|_| self.detail.is_none()) {
                        let captions = ui.available_width() >= 276.0;
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| lifecycle.controls(ui, engine, info, blocked, captions),
                        );
                    }
                };
                if ui.available_width() >= 390.0 {
                    ui.horizontal(|ui| {
                        tabs(ui);
                        actions(ui, lifecycle);
                    });
                } else {
                    ui.horizontal_wrapped(tabs);
                    actions(ui, lifecycle);
                }
                lifecycle.render(
                    ui,
                    engine,
                    engine_name,
                    info,
                    queue,
                    blocked || self.detail.is_some(),
                );
                if !matches!(self.tab, DetailTab::Overview | DetailTab::Stats) {
                    self.stats.pause();
                }
                if self.tab != DetailTab::Overview {
                    self.recent_logs.close();
                }
                if self.tab == DetailTab::Logs {
                    if let Some(id) = &self.selected {
                        self.logs.render(ui, engine, id, stale);
                    } else {
                        ui.label("Select a container to view its logs.");
                    }
                    return;
                }
                self.logs.close();
                if self.tab == DetailTab::Stats {
                    if let Some(id) = &self.selected {
                        let running = self
                            .rows
                            .iter()
                            .any(|row| row.id == *id && row.state == "running");
                        self.stats.render(ui, engine, id, running, blocked);
                    } else {
                        ui.label("Select a running container to view its stats.");
                    }
                    return;
                }
                if self.tab == DetailTab::Exec {
                    self.exec.render(
                        ui,
                        engine,
                        engine_name,
                        info,
                        blocked || self.detail.is_some(),
                    );
                    return;
                }
                self.overview(ui, engine, stale);
            });
    }
}
