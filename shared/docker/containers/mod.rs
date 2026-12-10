//! List containers and coordinate Overview, Logs, Stats, and Exec for the selected one.

pub(super) mod dialog_create_container;
pub(super) mod dialog_lifecycle;
pub(super) mod tab_logs;
pub(super) mod tab_stats;
pub(super) mod tab_exec;
pub(super) mod preview;

use super::{parse_inspect, parse_json_lines, Engine};
use egui::{Color32, RichText, Ui};
use serde::Deserialize;
use std::net::IpAddr;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
struct Container {
    #[serde(rename = "ID")]
    id: String,
    #[serde(rename = "Names")]
    name: String,
    #[serde(rename = "Image")]
    image: String,
    #[serde(rename = "State")]
    state: String,
    #[serde(rename = "Status", default)]
    status: String,
    #[serde(rename = "Ports", default)]
    ports: String,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Filter {
    #[default]
    All,
    Running,
    Stopped,
}

#[derive(Default, PartialEq)]
enum DetailTab {
    #[default]
    Overview,
    Logs,
    Stats,
    Exec,
}

#[derive(Default)]
pub struct Containers {
    filter: Filter,
    search: String,
    rows: Vec<Container>,
    visible: super::page::FilteredIndex<Filter>,
    public_visible: bool,
    inventory: Option<Receiver<Result<Vec<Container>, String>>>,
    inventory_error: Option<String>,
    selected: Option<String>,
    overview: Option<Result<serde_json::Value, String>>,
    detail: Option<Receiver<Result<serde_json::Value, String>>>,
    last_refresh: Option<Instant>,
    revision: u64,
    tab: DetailTab,
    stats: super::stats::Stats,
    exec_error: Option<String>,
    preview: super::tunnel::Preview,
    logs: super::logs::Logs,
    recent_logs: super::logs::Logs,
}

impl Containers {
    pub fn count(&self) -> Option<usize> {
        (!self.rows.is_empty()
            || (self.last_refresh.is_some()
                && self.inventory.is_none()
                && self.inventory_error.is_none()))
        .then_some(self.rows.len())
    }

    pub fn close_streams(&mut self) {
        self.preview.close();
        self.stats.close();
        self.logs.close();
        self.recent_logs.close();
    }

    pub fn invalidate(&mut self) {
        self.last_refresh = None;
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        revision: u64,
        lifecycle: &mut super::lifecycle::Lifecycle,
        queue: &mut super::jobs::JobQueue,
        engine_name: &str,
        stale: bool,
    ) {
        if stale {
            self.preview.close();
        }
        if let Some(result) = poll(&mut self.inventory) {
            match result {
                Ok(rows) => {
                    self.rows = rows;
                    self.visible.invalidate();
                    self.inventory_error = None;
                    if let Some(id) = self.selected.clone() {
                        if self.rows.iter().any(|row| row.id == id) {
                            if self.detail.is_none() {
                                self.select(ui, engine, id);
                            }
                        } else {
                            self.close_streams();
                            self.selected = None;
                            self.detail = None;
                            self.overview = None;
                        }
                    }
                }
                Err(error) => self.inventory_error = Some(error),
            }
        }
        if let Some(result) = poll(&mut self.detail) {
            self.preview.reconcile(result.as_ref().ok());
            self.overview = Some(result);
        }

        if !stale && self.inventory.is_none() && (self.last_refresh.is_none() || revision != self.revision) {
            let delay = self
                .last_refresh
                .map(|time| Duration::from_secs(1).saturating_sub(time.elapsed()))
                .unwrap_or_default();
            if delay.is_zero() {
                self.revision = revision;
                self.last_refresh = Some(Instant::now());
                self.inventory = Some(spawn(ui, engine, |engine| {
                    let output =
                        engine.read("ps", &["--all", "--no-trunc", "--format", "{{json .}}"])?;
                    parse_json_lines(&output)?
                        .into_iter()
                        .map(|value| {
                            serde_json::from_value(value).map_err(|error| error.to_string())
                        })
                        .collect()
                }));
            } else {
                ui.ctx().request_repaint_after(delay);
            }
        }

        let mut finished = false;
        let mut chosen = None;
        super::page::resource_panes(ui, |ui, pane| match pane {
            super::page::Pane::List => chosen = self.list(ui),
            super::page::Pane::Detail => {
                finished = self.details(ui, engine, lifecycle, queue, engine_name, stale);
            }
        });
        if let Some(id) = chosen {
            lifecycle.clear_review();
            self.select(ui, engine, id);
        }
    }

    pub(super) fn view_container(&mut self, ui: &Ui, engine: &Engine, id: String) {
        self.close_streams();
        self.tab = DetailTab::Overview;
        self.select(ui, engine, id);
    }

    fn select(&mut self, ui: &Ui, engine: &Engine, id: String) {
        if self.selected.as_deref() != Some(&id) {
            self.exec_error = None;
            self.close_streams();
            self.overview = None;
        }
        self.selected = Some(id.clone());
        self.detail = Some(spawn(ui, engine, move |engine| {
            if !super::valid_container_id(&id) {
                return Err("Docker returned an invalid container ID.".into());
            }
            parse_inspect(&engine.read("container", &["inspect", "--", &id])?)?
                .into_iter()
                .next()
                .ok_or_else(|| "Container is no longer available.".into())
        }));
    }

    fn list(&mut self, ui: &mut Ui) -> Option<String> {
        let mut chosen = None;
        egui::Frame::none()
            .fill(super::page::theme(ui).bg_card)
            .rounding(12.0)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    super::page::search(ui, &mut self.search, "Search containers");
                    super::page::filter(ui, &mut self.filter, Filter::All, "All");
                    super::page::filter(ui, &mut self.filter, Filter::Running, "Running");
                    super::page::filter(ui, &mut self.filter, Filter::Stopped, "Stopped");
                });
                if let Some(error) = &self.inventory_error {
                    ui.colored_label(super::page::theme(ui).danger, error);
                }
                if self.rows.is_empty() {
                    if self.inventory.is_some() {
                        ui.spinner();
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
                let p = super::page::theme(ui);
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
                super::page::table_header(ui, &columns);
                if self.public_visible {
                    ui.colored_label(
                        super::page::theme(ui).warning,
                        "Public bindings can bypass host firewall rules.",
                    );
                }
                egui::ScrollArea::vertical()
                    .max_height(ui.available_height())
                    .show(ui, |ui| {
                        for (index, &row_index) in self.visible.rows.iter().enumerate() {
                            let row = &self.rows[row_index];
                            let fill = if self.selected.as_deref() == Some(&row.id) {
                                super::page::theme(ui).bg_card_active
                            } else if index % 2 == 0 {
                                super::page::theme(ui).bg_subtle
                            } else {
                                super::page::theme(ui).bg_card
                            };
                            ui.push_id(&row.id, |ui| {
                                egui::Frame::none()
                                    .fill(fill)
                                    .rounding(6.0)
                                    .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            super::page::column(ui, name_width, 0.0,
                                                |ui| {
                                                    let label = egui::Label::new(
                                                        RichText::new(&row.name).strong().color(p.text_primary),
                                                    )
                                                    .truncate()
                                                    .sense(egui::Sense::click());
                                                    if ui.add(label).on_hover_text(&row.name).clicked() {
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
                                            super::page::column(ui, status_width, 20.0,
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
                                                if ui.button("View overview").clicked() {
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

    fn details(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        lifecycle: &mut super::lifecycle::Lifecycle,
        queue: &mut super::jobs::JobQueue,
        engine_name: &str,
        stale: bool,
    ) -> bool {
        let mut finished = false;
        egui::Frame::none().fill(super::page::theme(ui).bg_card).rounding(12.0).inner_margin(12.0).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let p = super::page::theme(ui);
            if let Some(Ok(info)) = &self.overview {
                let name = info["Name"].as_str().unwrap_or_default().trim_start_matches('/');
                let state = info["State"]["Status"].as_str().unwrap_or("Unavailable");
                let image = info["Config"]["Image"].as_str().unwrap_or("Unavailable");
                ui.horizontal_wrapped(|ui| {
                    ui.heading(name);
                    let color = if state == "running" { p.success } else { p.text_muted };
                    chip(ui, &format!("● {state}"), color);
                });
                ui.add(egui::Label::new(RichText::new(image).small().color(p.text_muted)).truncate()).on_hover_text(image);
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
            ui.separator();
            if !matches!(self.tab, DetailTab::Overview | DetailTab::Stats) { self.stats.close(); }
            if self.tab != DetailTab::Overview { self.recent_logs.close(); }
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
                    let running = self.rows.iter().any(|row| row.id == *id && row.state == "running");
                    self.stats.render(ui, engine, id, running, stale || self.inventory_error.is_some());
                } else {
                    ui.label("Select a running container to view its stats.");
                }
                return;
            }
            if self.tab == DetailTab::Exec {
                let info = self.overview.as_ref().and_then(|value| value.as_ref().ok());
                let blocked = stale || self.inventory_error.is_some() || self.detail.is_some();
                super::exec::render(ui, engine, engine_name, info, blocked, &mut self.exec_error);
                return;
            }
            egui::ScrollArea::vertical().id_salt("docker-overview").max_height(ui.available_height()).show(ui, |ui| {
                match &self.overview {
                    Some(Ok(info)) => {
                        let blocked = stale || self.inventory_error.is_some();
                        if self.detail.is_none() {
                            finished = lifecycle.render(ui, engine, engine_name, info, queue, blocked);
                        }
                        if let Some(id) = &self.selected {
                            let running = self.rows.iter().any(|row| row.id == *id && row.state == "running");
                            if running {
                                self.stats.render(ui, engine, id, true, blocked);
                            } else {
                                self.stats.close();
                            }
                        }
                        let created = info["Created"].as_str().unwrap_or("Unavailable");
                        let policy = info["HostConfig"]["RestartPolicy"]["Name"].as_str().unwrap_or("Unavailable");
                        ui.columns(2, |columns| {
                            super::page::tile(&mut columns[0], "Created", created);
                            super::page::tile(&mut columns[1], "Restart policy", policy);
                        });
                        if let Some(ports) = info["NetworkSettings"]["Ports"].as_object() {
                            ui.label(RichText::new("Published ports").strong().color(super::page::theme(ui).text_primary));
                            let mut published = false;
                            for (port, bindings) in ports {
                                for binding in bindings.as_array().into_iter().flatten() {
                                    let ip = binding["HostIp"].as_str().unwrap_or("?");
                                    let host_port = binding["HostPort"].as_str().unwrap_or("?");
                                    published = true;
                                    ui.horizontal_wrapped(|ui| {
                                        let address = if ip.contains(':') { format!("[{ip}]") } else { ip.into() };
                                        ui.label(RichText::new(format!("{address}:{host_port} → {port}")).color(super::page::theme(ui).text_primary));
                                        if let Engine::Remote(remote) = engine {
                                            self.preview.render(ui, remote, ip, host_port, port, stale);
                                        }
                                        if ip.parse::<IpAddr>().is_ok_and(|ip| !ip.is_loopback()) {
                                            chip(ui, "Public", super::page::theme(ui).warning);
                                            ui.label(RichText::new("Published ports can bypass host firewall rules.").color(super::page::theme(ui).warning));
                                        }
                                    });
                                }
                            }
                            if !published { ui.label(RichText::new("No published ports.").color(super::page::theme(ui).text_muted)); }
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
                    Some(Err(error)) => { ui.colored_label(super::page::theme(ui).danger, error); }
                    None if self.detail.is_some() => { ui.spinner(); }
                    None => { ui.label(RichText::new("Select a container to see its details.").color(super::page::theme(ui).text_muted)); }
                }
            });
        });
        finished
    }
}

pub(super) fn cell(ui: &mut Ui, text: &str, width: f32, color: Color32) {
    super::page::table_label(ui, width, egui::Label::new(RichText::new(text).color(color)))
    .on_hover_text(text);
}

pub(super) fn chip(ui: &mut Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(color.gamma_multiply(0.16))
        .rounding(100.0)
        .inner_margin(egui::Margin::symmetric(6.0, 2.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).small().color(color));
        });
}

fn public_summary(ports: &str) -> bool {
    ports.split(',').map(str::trim).any(|mapping| {
        mapping
            .split_once("->")
            .and_then(|(host, _)| host.rsplit_once(':'))
            .and_then(|(ip, _)| {
                ip.trim_start_matches('[')
                    .trim_end_matches(']')
                    .parse::<IpAddr>()
                    .ok()
            })
            .is_some_and(|ip| !ip.is_loopback())
    })
}

fn mount_description(mount: &serde_json::Value) -> String {
    let kind = mount["Type"].as_str().unwrap_or("mount");
    let source = mount["Name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .or_else(|| mount["Source"].as_str().filter(|source| !source.is_empty()));
    let destination = mount["Destination"].as_str().unwrap_or("Unavailable");
    let access = match mount["RW"].as_bool() {
        Some(true) => "read/write",
        Some(false) => "read-only",
        None => "access unavailable",
    };
    match source {
        Some(source) => format!("{source} → {destination} · {kind}, {access}"),
        None => format!("{destination} · {kind}, {access}"),
    }
}

pub(super) fn poll<T>(slot: &mut Option<Receiver<Result<T, String>>>) -> Option<Result<T, String>> {
    let result = match slot.as_ref()?.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err("Docker request disconnected.".into()),
    };
    *slot = None;
    Some(result)
}

pub(super) fn spawn<T: Send + 'static>(
    ui: &Ui,
    engine: &Engine,
    run: impl FnOnce(Engine) -> Result<T, String> + Send + 'static,
) -> Receiver<Result<T, String>> {
    let (tx, rx) = mpsc::channel();
    let engine = engine.clone();
    let context = ui.ctx().clone();
    let _ = std::thread::Builder::new()
        .name("docker-containers".into())
        .spawn(move || {
            let _ = tx.send(run(engine));
            context.request_repaint();
        });
    ui.ctx().request_repaint_after(Duration::from_millis(250));
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_badge_matches_non_loopback_published_bindings() {
        assert!(public_summary("127.0.0.1:8080->80/tcp, [::]:8443->443/tcp"));
        assert!(public_summary("0.0.0.0:3000->3000/tcp"));
        assert!(public_summary("192.0.2.4:8080->80/tcp"));
        assert!(public_summary("[2001:db8::1]:8080->80/tcp"));
        assert!(!public_summary("[::1]:8080->80/tcp"));
        assert!(!public_summary("127.0.0.1:8080->80/tcp, 5432/tcp"));
    }

    #[test]
    fn mount_details_show_engine_paths_and_access() {
        let bind =
            serde_json::json!({"Type":"bind","Source":"/srv/site","Destination":"/app","RW":false});
        assert_eq!(
            mount_description(&bind),
            "/srv/site → /app · bind, read-only"
        );
        let volume = serde_json::json!({"Type":"volume","Name":"site_data","Source":"/var/lib/docker/volumes/site_data/_data","Destination":"/data","RW":true});
        assert_eq!(
            mount_description(&volume),
            "site_data → /data · volume, read/write"
        );
    }
}
