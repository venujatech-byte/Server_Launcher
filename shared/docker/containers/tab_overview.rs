//! Draws the selected container overview and its links to other actions.

use crate::docker::{jobs, lifecycle, page, Engine};
use egui::{RichText, Ui};
use std::net::IpAddr;
use super::{backend::mount_description, chip, Containers, DetailTab};

impl Containers {
    pub(super) fn overview(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        lifecycle: &mut lifecycle::Lifecycle,
        queue: &mut jobs::JobQueue,
        engine_name: &str,
        stale: bool,
    ) -> bool {
        let mut finished = false;
        let p = page::theme(ui);
        egui::ScrollArea::vertical().id_salt("docker-overview").max_height(ui.available_height()).show(ui, |ui| {
            match &self.overview {
                Some(Ok(info)) => {
                    let blocked = stale || self.inventory_error.is_some();
                    if self.detail.is_none() {
                        finished = lifecycle.render(ui, engine, engine_name, info, queue, blocked);
                    }
                    let running = self.selected.as_ref().is_some_and(|id| {
                        self.rows.iter().any(|row| row.id == *id && row.state == "running")
                    });
                    if running {
                        self.stats.cached(ui);
                        if ui.small_button("Open Stats").clicked() {
                            self.tab = DetailTab::Stats;
                        }
                    } else {
                        self.stats.close();
                    }
                    let created = info["Created"].as_str().unwrap_or("Unavailable");
                    let policy = info["HostConfig"]["RestartPolicy"]["Name"].as_str().unwrap_or("Unavailable");
                    ui.columns(2, |columns| {
                        page::tile(&mut columns[0], "Created", created);
                        page::tile(&mut columns[1], "Restart policy", policy);
                    });
                    if let Some(ports) = info["NetworkSettings"]["Ports"].as_object() {
                        ui.label(RichText::new("Published ports").strong().color(page::theme(ui).text_primary));
                        let mut published = false;
                        for (port, bindings) in ports {
                            for binding in bindings.as_array().into_iter().flatten() {
                                let ip = binding["HostIp"].as_str().unwrap_or("?");
                                let host_port = binding["HostPort"].as_str().unwrap_or("?");
                                published = true;
                                ui.horizontal_wrapped(|ui| {
                                    let address = if ip.contains(':') { format!("[{ip}]") } else { ip.into() };
                                    ui.label(RichText::new(format!("{address}:{host_port} → {port}")).color(page::theme(ui).text_primary));
                                    if let Engine::Remote(remote) = engine {
                                        self.preview.render(ui, remote, ip, host_port, port, stale);
                                    }
                                    if ip.parse::<IpAddr>().is_ok_and(|ip| !ip.is_loopback()) {
                                        chip(ui, "Public", page::theme(ui).warning);
                                        ui.label(RichText::new("Published ports can bypass host firewall rules.").color(page::theme(ui).warning));
                                    }
                                });
                            }
                        }
                        if !published { ui.label(RichText::new("No published ports.").color(page::theme(ui).text_muted)); }
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.strong("Health");
                        if let Some(health) = info["State"]["Health"]["Status"].as_str() {
                            let color = match health {
                                "healthy" => p.success,
                                "unhealthy" => p.danger,
                                "starting" => p.warning,
                                _ => p.text_muted,
                            };
                            chip(ui, health, color);
                        } else {
                            ui.colored_label(p.text_muted, "No status reported");
                        }
                    });
                    if let Some(mounts) = info["Mounts"].as_array().filter(|mounts| !mounts.is_empty()) {
                        ui.strong("Mounts");
                        for mount in mounts {
                            let description = mount_description(mount);
                            ui.add(egui::Label::new(description).wrap().selectable(true));
                        }
                    }
                    if let Some(id) = &self.selected {
                        ui.add_space(5.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.strong("Recent logs");
                            if ui.small_button("Open Logs").clicked() {
                                self.tab = DetailTab::Logs;
                            }
                        });
                        self.recent_logs.preview(ui, engine, id, blocked);
                    }
                }
                Some(Err(error)) => { ui.colored_label(page::theme(ui).danger, error); }
                None if self.detail.is_some() => { ui.spinner(); }
                None => { ui.label(RichText::new("Select a container to see its details.").color(page::theme(ui).text_muted)); }
            }
        });
        finished
    }
}
