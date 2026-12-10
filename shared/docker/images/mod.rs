//! Read image inventory and inspection data for the Images tab.

pub(super) mod dialog_actions;
pub(super) mod catalog;
pub(super) mod archives;
pub(super) mod registry;

use super::{
    containers::{cell, chip, poll, spawn},
    page, parse_inspect, parse_json_lines, DockerCommand, Engine,
};
use egui::{RichText, Ui};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Image {
    #[serde(rename = "ID")]
    id: String,
    #[serde(rename = "Repository")]
    repository: String,
    #[serde(rename = "Tag")]
    tag: String,
    #[serde(rename = "Size")]
    size: String,
}

struct Inventory {
    images: Vec<Image>,
    dependents: Option<HashMap<String, Vec<String>>>,
}

#[derive(Deserialize)]
struct Use {
    id: String,
    image: String,
    name: String,
}

const LIST_FLAGS: &[&str] = &["--no-trunc", "--format", "{{json .}}"];
const USE_FORMAT: &str = r#"{"id":{{json .Id}},"image":{{json .Image}},"name":{{json .Name}}}"#;

fn inventory(engine: Engine) -> Result<Inventory, String> {
    let list = DockerCommand::new(engine.target(), "images").args(LIST_FLAGS.iter().copied());
    if let Some(snapshot) = super::inventory::remote_snapshot(&engine, list, USE_FORMAT) {
        let snapshot = snapshot?;
        let images = image_rows(&snapshot.rows)?;
        let dependents = if images.is_empty() {
            Some(HashMap::new())
        } else {
            snapshot.attachments.and_then(|(ids, inspected)| {
                let requested = parse_json_lines(&ids).ok()?;
                let requested = container_ids(&requested).ok()?;
                let mut result = HashMap::new();
                add_uses(&mut result, verified_uses(&inspected, &requested).ok()?);
                Some(result)
            })
        };
        return Ok(Inventory { images, dependents });
    }
    let images = image_rows(&engine.read("images", LIST_FLAGS)?)?;
    let dependents = if images.is_empty() {
        Some(HashMap::new())
    } else {
        dependents(&engine).ok()
    };
    Ok(Inventory { images, dependents })
}

fn image_rows(output: &str) -> Result<Vec<Image>, String> {
    output.lines().filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).map_err(|error| error.to_string()))
        .collect()
}

fn container_ids(rows: &[Value]) -> Result<Vec<&str>, String> {
    rows.iter().map(|id| id.as_str()
        .filter(|id| super::valid_container_id(id))
        .ok_or_else(|| "Docker returned an invalid container ID.".to_owned()))
        .collect()
}

fn add_uses(result: &mut HashMap<String, Vec<String>>, uses: Vec<Use>) {
    for row in uses {
        result.entry(row.image).or_default().push(row.name.trim_start_matches('/').into());
    }
}

pub(super) fn dependents(engine: &Engine) -> Result<HashMap<String, Vec<String>>, String> {
    let rows = engine.read("ps", &["--all", "--no-trunc", "--format", "{{json .ID}}"])?;
    let ids = parse_json_lines(&rows)?;
    let ids = container_ids(&ids)?;
    let mut result: HashMap<String, Vec<String>> = HashMap::new();
    for batch in ids.chunks(64) {
        let mut args = vec![
            "inspect",
            "--format",
            USE_FORMAT,
            "--",
        ];
        args.extend_from_slice(batch);
        let lines = engine.read("container", &args)?;
        add_uses(&mut result, verified_uses(&lines, batch)?);
    }
    Ok(result)
}

fn verified_uses(lines: &str, requested: &[&str]) -> Result<Vec<Use>, String> {
    let changed = "Container inventory changed while checking image dependencies. Refresh and try again.";
    let mut expected = requested.iter().copied().collect::<HashSet<_>>();
    if expected.len() != requested.len() {
        return Err(changed.into());
    }
    let rows = lines.lines().filter(|line| !line.trim().is_empty())
        .map(serde_json::from_str::<Use>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Docker returned unreadable image dependencies.".to_owned())?;
    if !rows.iter().all(|row| expected.remove(row.id.as_str())) || !expected.is_empty() {
        return Err(changed.into());
    }
    Ok(rows)
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Filter {
    #[default]
    All,
    InUse,
    Unused,
}

#[derive(Default, PartialEq)]
enum Tab {
    #[default]
    Overview,
    Layers,
    History,
}

#[derive(Default)]
pub struct Images {
    filter: Filter,
    tab: Tab,
    query: String,
    current: Option<Inventory>,
    visible: page::FilteredIndex<Filter>,
    pending: Option<Receiver<Result<Inventory, String>>>,
    error: Option<String>,
    selected: Option<(String, String, String)>,
    inspect: Option<Result<Value, String>>,
    inspect_pending: Option<Receiver<Result<Value, String>>>,
    history: Option<Result<Vec<Value>, String>>,
    history_pending: Option<Receiver<Result<Vec<Value>, String>>>,
    updated: Option<Instant>,
    revision: u64,
    focus: Option<(String, String)>,
}

impl Images {
    pub(super) fn focus(&mut self, id: String, tag: String) {
        self.filter = Filter::All;
        self.tab = Tab::default();
        self.query.clear();
        self.focus = Some((id, tag));
        self.invalidate();
    }
    pub fn count(&self) -> Option<usize> {
        self.current
            .as_ref()
            .map(|inventory| inventory.images.len())
    }

    pub fn invalidate(&mut self) {
        self.updated = None;
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        revision: u64,
        actions: &mut super::image_actions::ImageActions,
        stale: bool,
    ) {
        if let Some(result) = poll(&mut self.pending) {
            match result {
                Ok(inventory) => {
                    if self.selected.as_ref().is_some_and(|key| {
                        !inventory.images.iter().any(|image| matches_key(image, key))
                    }) {
                        self.select(ui, engine, None);
                    }
                    self.error = None;
                    if let Some((id, tag)) = self.focus.take() {
                        let mut matching = inventory.images.iter().filter(|image| image.id == id);
                        let preferred = matching
                            .clone()
                            .find(|image| format!("{}:{}", image.repository, image.tag) == tag)
                            .or_else(|| matching.next());
                        self.select(
                            ui,
                            engine,
                            preferred.map(|image| {
                                (
                                    image.id.clone(),
                                    image.repository.clone(),
                                    image.tag.clone(),
                                )
                            }),
                        );
                        if preferred.is_none() {
                            self.error =
                                Some(format!("Built image {id} is unavailable on this engine."));
                        }
                    }
                    self.current = Some(inventory);
                    self.visible.invalidate();
                }
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(result) = poll(&mut self.inspect_pending) {
            self.inspect = Some(result);
        }
        if let Some(result) = poll(&mut self.history_pending) {
            self.history = Some(result);
        }
        if !stale && self.pending.is_none() && (self.updated.is_none() || self.revision != revision) {
            let wait = self.updated.map_or(Duration::ZERO, |then| {
                Duration::from_secs(1).saturating_sub(then.elapsed())
            });
            if wait.is_zero() {
                self.revision = revision;
                self.updated = Some(Instant::now());
                self.pending = Some(spawn(ui, engine, inventory));
            } else {
                ui.ctx().request_repaint_after(wait);
            }
        }

        let mut chosen = None;
        page::resource_panes(ui, |ui, pane| match pane {
            page::Pane::List => chosen = self.list(ui),
            page::Pane::Detail => self.details(ui, engine, actions, stale),
        });
        if chosen.is_some() {
            self.select(ui, engine, chosen);
        }
    }

    fn select(&mut self, ui: &Ui, engine: &Engine, key: Option<(String, String, String)>) {
        self.inspect = None;
        self.history = None;
        self.history_pending = None;
        self.inspect_pending = key.as_ref().map(|(id, _, _)| {
            let id = id.clone();
            spawn(ui, engine, move |engine| {
                validate_id(&id)?;
                inspect_image(&engine, &id)
            })
        });
        self.selected = key;
    }

    fn list(&mut self, ui: &mut Ui) -> Option<(String, String, String)> {
        let mut chosen = None;
        panel(ui, |ui| {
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
                    ui.spinner();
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
            let width = (ui.available_width() - 118.0).max(0.0);
            let widths = [width * 0.55, width * 0.21, width * 0.24];
            page::table_header(ui, &[
                ("REPOSITORY", widths[0]),
                ("TAG", widths[1]),
                ("SIZE", widths[2]),
                ("IN USE", 62.0),
            ]);
            self.visible.update(&self.query, self.filter, &inventory.images, |image, filter, search| {
                let used = inventory.dependents.as_ref().map(|deps| deps.contains_key(&image.id));
                (filter != Filter::InUse || used == Some(true))
                    && (filter != Filter::Unused || used == Some(false))
                    && (search.is_empty() || format!("{}:{} {}", image.repository, image.tag, image.id)
                        .to_lowercase().contains(search))
            });
            if self.visible.rows.is_empty() {
                ui.label("No images match these filters.");
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt("docker-image-list")
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    for (visible, &index) in self.visible.rows.iter().enumerate() {
                        let image = &inventory.images[index];
                        let used = inventory.dependents.as_ref().map(|deps| deps.contains_key(&image.id));
                        let selected = self
                            .selected
                            .as_ref()
                            .is_some_and(|key| matches_key(image, key));
                        let fill = if selected {
                            page::theme(ui).bg_card_active
                        } else if visible % 2 == 0 {
                            page::theme(ui).bg_subtle
                        } else {
                            page::theme(ui).bg_card
                        };
                        ui.push_id((&image.id, &image.repository, &image.tag), |ui| {
                            egui::Frame::none()
                                .fill(fill)
                                .rounding(6.0)
                                .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        let name = egui::Label::new(
                                            RichText::new(&image.repository)
                                                .strong()
                                                .color(page::theme(ui).text_primary),
                                        )
                                        .truncate()
                                        .halign(egui::Align::Min)
                                        .sense(egui::Sense::click());
                                        if page::table_label(ui, widths[0], name)
                                            .on_hover_text(&image.repository)
                                            .clicked()
                                        {
                                            chosen = Some((
                                                image.id.clone(),
                                                image.repository.clone(),
                                                image.tag.clone(),
                                            ));
                                        }
                                        cell(ui, &image.tag, widths[1], page::theme(ui).text_primary);
                                        let size =
                                            super::parse_formatted_bytes(image.size.as_str());
                                        cell(
                                            ui,
                                            if size.value.is_some() {
                                                &size.raw
                                            } else {
                                                "Unavailable"
                                            },
                                            widths[2],
                                            page::theme(ui).text_primary,
                                        );
                                        page::column(ui, 62.0, 20.0,
                                            |ui| match used {
                                                Some(true) => chip(ui, "● Yes", page::theme(ui).success),
                                                Some(false) => chip(ui, "No", page::theme(ui).text_muted),
                                                None => chip(ui, "Unknown", page::theme(ui).warning),
                                            },
                                        );
                                        ui.menu_button("⋯", |ui| {
                                            if ui.button("View overview").clicked() {
                                                self.tab = Tab::Overview;
                                                chosen = Some((
                                                    image.id.clone(),
                                                    image.repository.clone(),
                                                    image.tag.clone(),
                                                ));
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
        actions: &mut super::image_actions::ImageActions,
        stale: bool,
    ) {
        panel(ui, |ui| {
            let Some((id, repo, tag)) = &self.selected else {
                ui.label("Select an image to inspect it.");
                return;
            };
            ui.label(
                RichText::new(format!("{repo}:{tag}"))
                    .text_style(egui::TextStyle::Heading)
                    .strong()
                    .color(page::theme(ui).text_primary),
            );
            let dependents = self
                .current
                .as_ref()
                .and_then(|inventory| inventory.dependents.as_ref())
                .map(|deps| deps.get(id).map_or(&[][..], Vec::as_slice));
            actions.controls(
                ui,
                super::image_actions::Selection {
                    id,
                    repository: repo,
                    tag,
                    inspect: self
                        .inspect
                        .as_ref()
                        .and_then(|result| result.as_ref().ok()),
                    dependents,
                },
                stale || self.error.is_some(),
            );
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Overview, "Overview");
                ui.selectable_value(&mut self.tab, Tab::Layers, "Layers");
                ui.selectable_value(&mut self.tab, Tab::History, "History");
            });
            if self.tab == Tab::History && self.history.is_none() && self.history_pending.is_none()
            {
                let id = id.clone();
                self.history_pending = Some(spawn(ui, engine, move |engine| {
                    validate_id(&id)?;
                    parse_json_lines(&engine.read(
                        "image",
                        &["history", "--no-trunc", "--format", "{{json .}}", "--", &id],
                    )?)
                }));
            }

            egui::ScrollArea::vertical()
                .id_salt("docker-image-details")
                .max_height(ui.available_height())
                .show(ui, |ui| match self.tab {
                    Tab::History => match &self.history {
                        Some(Ok(rows)) if rows.is_empty() => {
                            ui.label("Docker returned no image history.");
                        }
                        Some(Ok(rows)) => {
                            for row in rows {
                                tile(
                                    ui,
                                    row["CreatedSince"].as_str().unwrap_or("Build step"),
                                    row["CreatedBy"].as_str().unwrap_or("Unavailable"),
                                );
                            }
                        }
                        Some(Err(error)) => {
                            ui.colored_label(page::theme(ui).danger, error);
                        }
                        None => {
                            ui.spinner();
                        }
                    },
                    Tab::Overview | Tab::Layers => match &self.inspect {
                        Some(Ok(info)) if self.tab == Tab::Layers => {
                            let layers = info["RootFS"]["Layers"].as_array();
                            if let Some(layers) = layers.filter(|layers| !layers.is_empty()) {
                                for (index, layer) in layers.iter().enumerate() {
                                    tile(
                                        ui,
                                        &format!("Layer {}", index + 1),
                                        layer.as_str().unwrap_or("Unavailable"),
                                    );
                                }
                            } else {
                                ui.label("No filesystem layers reported.");
                            }
                        }
                        Some(Ok(info)) => {
                            let os = info["Os"].as_str().unwrap_or("Unavailable");
                            let arch = info["Architecture"].as_str().unwrap_or("Unavailable");
                            let size = info["Size"].as_u64().map_or_else(
                                || "Unavailable".to_owned(),
                                |size| format!("{:.1} MiB", size as f64 / 1_048_576.0),
                            );
                            for row in [
                                [
                                    ("Image ID", info["Id"].as_str().unwrap_or(id)),
                                    ("Platform", &format!("{os}/{arch}")),
                                ],
                                [
                                    ("Created", info["Created"].as_str().unwrap_or("Unavailable")),
                                    ("Size", &size),
                                ],
                            ] {
                                if ui.available_width() >= 290.0 {
                                    ui.columns(2, |columns| {
                                        for (column, (label, value)) in columns.iter_mut().zip(row)
                                        {
                                            tile(column, label, value);
                                        }
                                    });
                                } else {
                                    for (label, value) in row {
                                        tile(ui, label, value);
                                    }
                                }
                            }
                        }
                        Some(Err(error)) => {
                            ui.colored_label(page::theme(ui).danger, error);
                        }
                        None => {
                            ui.spinner();
                        }
                    },
                });
        });
    }
}

pub(super) fn inspect_image(engine: &Engine, selector: &str) -> Result<Value, String> {
    parse_inspect(&engine.read("image", &["inspect", "--", selector])?)?
        .into_iter()
        .next()
        .ok_or_else(|| "Docker returned no image details.".into())
}

fn matches_key(image: &Image, key: &(String, String, String)) -> bool {
    image.id == key.0 && image.repository == key.1 && image.tag == key.2
}

pub(super) fn validate_id(id: &str) -> Result<(), String> {
    if id
        .strip_prefix("sha256:")
        .is_some_and(super::valid_container_id)
    {
        Ok(())
    } else {
        Err("Docker returned an invalid image ID.".into())
    }
}

fn panel(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    egui::Frame::none()
        .fill(page::theme(ui).bg_card)
        .rounding(12.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui);
        });
}

fn tile(ui: &mut Ui, label: &str, value: &str) {
    egui::Frame::none()
        .fill(page::theme(ui).bg_subtle)
        .rounding(7.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(label).color(page::theme(ui).text_muted));
            ui.add(egui::Label::new(value).truncate()).on_hover_text(value);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_details_require_a_full_digest() {
        assert!(validate_id(&format!("sha256:{}", "a".repeat(64))).is_ok());
        assert!(validate_id("sha256:abc").is_err());
        assert!(validate_id("--format").is_err());
    }

    #[test]
    fn image_dependencies_require_exactly_the_requested_containers() {
        let record = |id: &str| serde_json::json!({"id": id, "image": "image-id", "name": "/app"}).to_string();
        let first = record("first");
        let second = record("second");
        assert!(verified_uses(&format!("{second}\n{first}"), &["first", "second"]).is_ok());
        assert!(verified_uses(&first, &["first", "second"]).is_err());
        assert!(verified_uses(&format!("{first}\n{first}"), &["first", "second"]).is_err());
        assert!(verified_uses(&second, &["first"]).is_err());
    }
}
