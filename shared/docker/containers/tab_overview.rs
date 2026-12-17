//! Draws the selected container overview and its links to other actions.

use super::{backend::mount_details, Containers, DetailTab};
use crate::docker::{page, Engine};
use egui::{RichText, Ui};
use std::net::IpAddr;

impl Containers {
    pub(super) fn overview(&mut self, ui: &mut Ui, engine: &Engine, stale: bool) {
        let p = page::theme(ui);
        egui::ScrollArea::vertical().id_salt("docker-overview").max_height(ui.available_height()).show(ui, |ui| {
            match &self.overview {
                Some(Ok(info)) => {
                    let blocked = stale || self.inventory_error.is_some();
                    if let Some(id) = self.selected.as_ref().filter(|id| {
                        self.rows.iter().any(|row| row.id == **id && row.state == "running")
                    }) {
                        self.stats.snapshot(ui, engine, id, blocked);
                    } else {
                        self.stats.close();
                    }
                    crate::docker::ui_kit::detail_card(ui, |ui| {

                        let policy = info["HostConfig"]["RestartPolicy"]["Name"].as_str().unwrap_or("Unavailable");
                        let image = info["Config"]["Image"].as_str().unwrap_or("Unavailable");
                        overview_field(ui, "Image", |ui| { crate::docker::ui_kit::copy_value(ui, image, "Copy image reference"); });
                        if let Some(ports) = info["NetworkSettings"]["Ports"].as_object() {
                            overview_field(ui, "Ports", |ui| {
                            let mut published = false;
                            for (port, bindings) in ports {
                                for binding in bindings.as_array().into_iter().flatten() {
                                    let ip = binding["HostIp"].as_str().unwrap_or("?");
                                    let host_port = binding["HostPort"].as_str().unwrap_or("?");
                                    published = true;
                                    ui.horizontal_wrapped(|ui| {
                                        let address = if ip.contains(':') { format!("[{ip}]") } else { ip.into() };
                                        ui.monospace(format!("{address}:{host_port} → {port}"));
                                        if ip.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()) {
                                            super::chip(ui, "Loopback", p.success);
                                        }
                                        if let Engine::Remote(remote) = engine {
                                            self.preview.render(ui, remote, ip, host_port, port, stale);
                                        }
                                        if ip.parse::<IpAddr>().is_ok_and(|ip| !ip.is_loopback()) {
                                            page::status_dot(ui, "Public", p.warning, true);
                                            ui.label(RichText::new("Published ports can bypass host firewall rules.").color(page::theme(ui).warning));
                                        }
                                    });
                                }
                            }
                            if !published { ui.colored_label(p.text_muted, "No published ports"); }
                            });
                        }
                        if let Some(mounts) = info["Mounts"].as_array().filter(|mounts| !mounts.is_empty()) {
                            overview_field(ui, "Mounts", |ui| {
                                for mount in mounts {
                                    let (path, kind, access) = mount_details(mount);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add(egui::Label::new(RichText::new(path).monospace()).wrap().selectable(true));
                                        super::chip(ui, kind, p.text_muted);
                                        super::chip(ui, access, p.text_muted);
                                    });
                                }
                            });
                        }
                        overview_field(ui, "Restart policy", |ui| { super::chip(ui, policy, p.text_secondary); });
                        overview_field(ui, "Health", |ui| {
                            if let Some(health) = info["State"]["Health"]["Status"].as_str() {
                                let color = match health {
                                    "healthy" => p.success,
                                    "unhealthy" => p.danger,
                                    "starting" => p.warning,
                                    _ => p.text_muted,
                                };
                                ui.colored_label(color, health);
                            } else if info["Config"]["Healthcheck"].is_null()
                                || info["Config"]["Healthcheck"]["Test"][0].as_str() == Some("NONE")
                            {
                                super::chip(ui, "No health check configured", p.text_muted);
                            } else {
                                ui.colored_label(p.text_muted, "No status reported");
                            }
                        });
                        if let Some(created) = info["Created"].as_str() {
                            let timestamp = chrono::DateTime::parse_from_rfc3339(created)
                                .map(|date| date.with_timezone(&chrono::Utc).format("%b %-d, %Y, %H:%M UTC").to_string())
                                .unwrap_or_else(|_| created.to_owned());
                            overview_field(ui, "Created", |ui| { ui.label(timestamp).on_hover_text(created); });
                        }
                    });
                    if let Some(id) = &self.selected {
                        ui.add_space(5.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.strong("Recent logs");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.link(format!("Open logs  {}", crate::lucide::CHEVRON_RIGHT)).clicked() {
                                    self.tab = DetailTab::Logs;
                                }
                            });
                        });
                        self.recent_logs.preview(ui, engine, id, blocked);
                    }
                }
                Some(Err(error)) => { ui.colored_label(page::theme(ui).danger, error); }
                None if self.detail.is_some() => { ui.spinner(); }
                None => { ui.label(RichText::new("Select a container to see its details.").color(page::theme(ui).text_muted)); }
            }
        });
    }
}

fn overview_field(ui: &mut Ui, label: &str, value: impl FnOnce(&mut Ui)) {
    let p = page::theme(ui);
    ui.horizontal_top(|ui| {
        page::cell(ui, label, 86.0, p.text_muted);
        ui.vertical(value);
    });
    ui.add_space(3.0);
}
