//! Draws the selected container header and dispatches its detail tabs.

use super::{Containers, DetailTab};
use crate::docker::{exec, jobs, lifecycle, page, Engine};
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
                if let Some(Ok(info)) = &self.overview {
                    let name = info["Name"]
                        .as_str()
                        .unwrap_or_default()
                        .trim_start_matches('/');
                    let state = info["State"]["Status"].as_str().unwrap_or("Unavailable");
                    let image = info["Config"]["Image"].as_str().unwrap_or("Unavailable");
                    page::detail_header(
                        ui,
                        |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(name).heading().strong())
                                        .truncate(),
                                )
                                .on_hover_text(name);
                                let running = state == "running";
                                let color = if running { p.success } else { p.text_muted };
                                page::status_dot(
                                    ui,
                                    if running { "Running" } else { state },
                                    color,
                                    running,
                                );
                            });
                            let id = info["Id"].as_str().unwrap_or_default();
                            let short_id = id.get(..12).unwrap_or(id);
                            let subtitle = if short_id.is_empty() {
                                image.to_owned()
                            } else {
                                format!("{image} · {short_id}")
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&subtitle).small().color(p.text_muted),
                                )
                                .truncate(),
                            )
                            .on_hover_text(subtitle);
                        },
                        |ui| {
                            if self.tab == DetailTab::Overview && self.detail.is_none() {
                                lifecycle.controls(
                                    ui,
                                    engine,
                                    info,
                                    stale || self.inventory_error.is_some(),
                                );
                            }
                        },
                    );
                }
                if self.selected.is_none() {
                    ui.colored_label(p.text_muted, "Select a container to see its details.");
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.tab, DetailTab::Overview, "Overview");
                    ui.selectable_value(&mut self.tab, DetailTab::Logs, "Logs");
                    ui.selectable_value(&mut self.tab, DetailTab::Stats, "Stats");
                    ui.selectable_value(&mut self.tab, DetailTab::Exec, "Exec");
                });
                ui.add_space(4.0);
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
                        self.stats.render(
                            ui,
                            engine,
                            id,
                            running,
                            stale || self.inventory_error.is_some(),
                        );
                    } else {
                        ui.label("Select a running container to view its stats.");
                    }
                    return;
                }
                if self.tab == DetailTab::Exec {
                    let info = self.overview.as_ref().and_then(|value| value.as_ref().ok());
                    let blocked = stale || self.inventory_error.is_some() || self.detail.is_some();
                    exec::render(ui, engine, engine_name, info, blocked, &mut self.exec_error);
                    return;
                }
                self.overview(ui, engine, lifecycle, queue, engine_name, stale);
            });
    }
}
