use super::{parse_inspect, parse_json_lines, Engine};
use egui::{Color32, RichText, Ui};
use serde::Deserialize;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

pub(super) const SELECTED: Color32 = Color32::from_rgb(29, 58, 102);
pub(super) const ALTERNATE: Color32 = Color32::from_rgb(26, 31, 49);
pub(super) const TILE: Color32 = Color32::from_rgb(29, 33, 51);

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
    #[serde(rename = "Ports", default)]
    ports: String,
}

#[derive(Default, PartialEq)]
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
        if let Some(result) = poll(&mut self.inventory) {
            match result {
                Ok(rows) => {
                    self.rows = rows;
                    self.inventory_error = None;
                    if let Some(id) = self.selected.clone() {
                        if self.rows.iter().any(|row| row.id == id) {
                            self.select(ui, engine, id);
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
            self.overview = Some(result);
        }

        if self.inventory.is_none() && (self.last_refresh.is_none() || revision != self.revision) {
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
        let chosen;
        let wide = ui.available_width() >= 780.0;
        let available_height = ui.available_height().max(120.0);
        let list_height = if wide {
            available_height
        } else {
            available_height * 0.54
        };
        if wide {
            let width = ui.available_width() * 0.56;
            chosen = ui
                .horizontal_top(|ui| {
                    let chosen = ui
                        .vertical(|ui| {
                            ui.set_min_width(width);
                            ui.set_max_width(width);
                            self.list(ui, list_height)
                        })
                        .inner;
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        finished = self.details(
                            ui,
                            available_height,
                            engine,
                            lifecycle,
                            queue,
                            engine_name,
                            stale,
                        );
                    });
                    chosen
                })
                .inner;
        } else {
            chosen = self.list(ui, list_height);
            finished = self.details(
                ui,
                available_height * 0.40,
                engine,
                lifecycle,
                queue,
                engine_name,
                stale,
            );
        }
        if finished {
            self.invalidate();
        }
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
        }
        self.selected = Some(id.clone());
        self.overview = None;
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

    fn list(&mut self, ui: &mut Ui, height: f32) -> Option<String> {
        let mut chosen = None;
        egui::Frame::none()
            .fill(super::page::PANEL)
            .rounding(12.0)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text("Search containers")
                            .desired_width(180.0),
                    );
                    ui.selectable_value(&mut self.filter, Filter::All, "All");
                    ui.selectable_value(&mut self.filter, Filter::Running, "Running");
                    ui.selectable_value(&mut self.filter, Filter::Stopped, "Stopped");
                });
                if let Some(error) = &self.inventory_error {
                    ui.colored_label(super::page::DANGER, error);
                }
                if self.rows.is_empty() {
                    if self.inventory.is_some() {
                        ui.spinner();
                    } else if self.inventory_error.is_none() {
                        ui.label("No containers on this engine.");
                    }
                    return;
                }
                let search = self.search.trim().to_lowercase();
                let matches = self.rows.iter().filter(|row| {
                    let state = match self.filter {
                        Filter::All => true,
                        Filter::Running => row.state == "running",
                        Filter::Stopped => {
                            matches!(row.state.as_str(), "exited" | "dead" | "created")
                        }
                    };
                    state
                        && (row.name.to_lowercase().contains(&search)
                            || row.image.to_lowercase().contains(&search)
                            || row.id.contains(&search))
                });
                let rows = matches.collect::<Vec<_>>();
                if rows.is_empty() {
                    ui.label("No containers match these filters.");
                    return;
                }
                let show_image = ui.available_width() >= 380.0;
                let name_width = (ui.available_width() * 0.30).min(165.0);
                let image_width = (ui.available_width() * 0.26).min(150.0);
                ui.horizontal(|ui| {
                    cell(ui, "NAME", name_width, super::page::MUTED);
                    if show_image {
                        cell(ui, "IMAGE", image_width, super::page::MUTED);
                    }
                    ui.label(RichText::new("STATUS").color(super::page::MUTED));
                });
                if rows.iter().any(|row| public_summary(&row.ports)) {
                    ui.colored_label(
                        super::page::WARNING,
                        "Public bindings can bypass host firewall rules.",
                    );
                }
                egui::ScrollArea::vertical()
                    .max_height((height - 105.0).max(60.0))
                    .show(ui, |ui| {
                        for (index, row) in rows.iter().enumerate() {
                            let fill = if self.selected.as_deref() == Some(&row.id) {
                                SELECTED
                            } else if index % 2 == 0 {
                                ALTERNATE
                            } else {
                                super::page::PANEL
                            };
                            ui.push_id(&row.id, |ui| {
                                egui::Frame::none()
                                    .fill(fill)
                                    .rounding(6.0)
                                    .inner_margin(5.0)
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.horizontal_wrapped(|ui| {
                                            let label = egui::Label::new(
                                                RichText::new(&row.name)
                                                    .strong()
                                                    .color(super::page::TEXT),
                                            )
                                            .truncate()
                                            .sense(egui::Sense::click());
                                            if ui
                                                .add_sized([name_width, 22.0], label)
                                                .on_hover_text(&row.name)
                                                .clicked()
                                            {
                                                chosen = Some(row.id.clone());
                                            }
                                            if show_image {
                                                cell(
                                                    ui,
                                                    &row.image,
                                                    image_width,
                                                    super::page::TEXT,
                                                );
                                            }
                                            let color = match row.state.as_str() {
                                                "running" => super::page::ONLINE,
                                                "paused" | "restarting" => super::page::WARNING,
                                                _ => super::page::MUTED,
                                            };
                                            chip(ui, &format!("● {}", row.state), color);
                                            if public_summary(&row.ports) {
                                                chip(ui, "Public", super::page::WARNING);
                                            }
                                            ui.menu_button("⋯", |ui| {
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
        height: f32,
        engine: &Engine,
        lifecycle: &mut super::lifecycle::Lifecycle,
        queue: &mut super::jobs::JobQueue,
        engine_name: &str,
        stale: bool,
    ) -> bool {
        let mut finished = false;
        egui::Frame::none().fill(super::page::PANEL).rounding(12.0).inner_margin(12.0).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, DetailTab::Overview, "Overview");
                ui.selectable_value(&mut self.tab, DetailTab::Logs, "Logs");
                ui.selectable_value(&mut self.tab, DetailTab::Stats, "Stats");
                ui.selectable_value(&mut self.tab, DetailTab::Exec, "Exec");
            });
            if self.tab != DetailTab::Stats { self.stats.close(); }
            if self.tab == DetailTab::Logs {
                if let Some(id) = &self.selected {
                    self.logs.render(ui, engine, id, height);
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
                super::exec::render(ui, engine, engine_name, info, stale || self.inventory_error.is_some(), &mut self.exec_error);
                return;
            }
            egui::ScrollArea::vertical().id_salt("docker-overview").max_height((height - 55.0).max(45.0)).show(ui, |ui| {
                match &self.overview {
                    Some(Ok(info)) => {
                            finished = lifecycle.render(ui, engine, engine_name, info, queue, stale || self.inventory_error.is_some());
                        for (label, value) in [
                            ("Name", info["Name"].as_str().map(|value| value.trim_start_matches('/'))),
                            ("Image", info["Config"]["Image"].as_str()),
                            ("State", info["State"]["Status"].as_str()),
                            ("Created", info["Created"].as_str()),
                            ("Restart policy", info["HostConfig"]["RestartPolicy"]["Name"].as_str()),
                        ] {
                            egui::Frame::none().fill(TILE).rounding(7.0).inner_margin(8.0).show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(RichText::new(label).color(super::page::MUTED));
                                ui.label(RichText::new(value.unwrap_or("Unavailable")).color(super::page::TEXT));
                            });
                        }
                        if let Some(ports) = info["NetworkSettings"]["Ports"].as_object() {
                            ui.label(RichText::new("Published ports").strong().color(super::page::TEXT));
                            let mut published = false;
                            for (port, bindings) in ports {
                                for binding in bindings.as_array().into_iter().flatten() {
                                    let ip = binding["HostIp"].as_str().unwrap_or("?");
                                    let host_port = binding["HostPort"].as_str().unwrap_or("?");
                                    published = true;
                                    ui.horizontal_wrapped(|ui| {
                                        let address = if ip.contains(':') { format!("[{ip}]") } else { ip.into() };
                                        ui.label(RichText::new(format!("{address}:{host_port} → {port}")).color(super::page::TEXT));
                                        if let Engine::Remote(remote) = engine {
                                            self.preview.render(ui, remote, ip, host_port, stale);
                                        }
                                        if matches!(ip, "0.0.0.0" | "::") {
                                            chip(ui, "Public", super::page::WARNING);
                                            ui.label(RichText::new("Published ports can bypass host firewall rules.").color(super::page::WARNING));
                                        }
                                    });
                                }
                            }
                            if !published { ui.label(RichText::new("No published ports.").color(super::page::MUTED)); }
                        }
                    }
                    Some(Err(error)) => { ui.colored_label(super::page::DANGER, error); }
                    None if self.detail.is_some() => { ui.spinner(); }
                    None => { ui.label(RichText::new("Select a container to see its details.").color(super::page::MUTED)); }
                }
            });
        });
        finished
    }
}

pub(super) fn cell(ui: &mut Ui, text: &str, width: f32, color: Color32) {
    ui.add_sized(
        [width, 20.0],
        egui::Label::new(RichText::new(text).color(color)).truncate(),
    )
    .on_hover_text(text);
}

pub(super) fn chip(ui: &mut Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(color.gamma_multiply(0.26))
        .rounding(100.0)
        .inner_margin(egui::Margin::symmetric(7.0, 3.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(color));
        });
}

fn public_summary(ports: &str) -> bool {
    ports.split(',').map(str::trim).any(|port| {
        port.contains("->")
            && (port.starts_with("0.0.0.0:")
                || port.starts_with(":::")
                || port.starts_with("[::]:"))
    })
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
    fn public_badge_only_matches_published_wildcard_bindings() {
        assert!(public_summary("127.0.0.1:8080->80/tcp, [::]:8443->443/tcp"));
        assert!(public_summary("0.0.0.0:3000->3000/tcp"));
        assert!(!public_summary("127.0.0.1:8080->80/tcp, 5432/tcp"));
    }
}
