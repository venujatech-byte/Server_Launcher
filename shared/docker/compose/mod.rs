//! Wire Compose inventory, review, actions, and logs into the resource page.

pub(super) mod actions;
mod editor;
mod projects;
mod review;
mod transport;
#[cfg(test)]
mod tests;

pub(super) use review::{effective_config_digest, observed_project_status};
pub(super) use transport::{capture, compose_command};

use projects::{list, parent, rows, valid_name, Inventory, ProjectRow};
use review::{review, service_rows, Review};
use transport::compose_query;

use super::{
    containers::{chip, poll, spawn},
    image_actions::valid_reference,
    jobs::JobTarget,
    page, parse_json_lines, DockerCommand, Engine,
};
use egui::{RichText, Ui};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::IpAddr,
    path::Path,
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct Project {
    pub(super) name: String,
    pub(super) directory: String,
    pub(super) files: Vec<String>,
}

#[derive(Default, PartialEq)]
enum Filter {
    #[default]
    All,
    Running,
    Stopped,
}

#[derive(Default, PartialEq)]
enum Detail {
    #[default]
    Services,
    Config,
    Logs,
}

#[derive(Default)]
struct Editor {
    create: bool,
    name: String,
    directory: String,
    files: String,
    service: String,
    image: String,
    error: Option<String>,
}

#[derive(Default)]
pub struct Compose {
    target: Option<JobTarget>,
    opened: Vec<(JobTarget, Project)>,
    rows: Vec<ProjectRow>,
    list_request: Option<Receiver<Result<Inventory, String>>>,
    list_error: Option<String>,
    list_loaded: bool,
    unavailable: bool,
    list_at: Option<Instant>,
    list_revision: u64,
    filter: Filter,
    search: String,
    selected: Option<Project>,
    editor: Option<Editor>,
    pending_create: Option<Receiver<Result<Project, String>>>,
    review: Option<Result<Review, String>>,
    pending_review: Option<Receiver<Result<Review, String>>>,
    validation: Option<Result<(), String>>,
    pending_validation: Option<Receiver<Result<(), String>>>,
    detail: Detail,
    actions: super::compose_actions::Actions,
    logs: super::logs::Logs,
}

impl Compose {
    pub fn count(&self, engine: &Engine) -> Option<usize> {
        (self.target.as_ref() == Some(&engine.job_target()) && self.list_loaded)
            .then_some(self.rows.len())
    }

    pub fn invalidate(&mut self) {
        self.list_at = None;
    }

    pub fn close_editor(&mut self) {
        self.actions.close();
        self.logs.close();
        if self.pending_create.is_none() {
            self.editor = None;
        }
    }

    pub fn available(&self, engine: &Engine) -> bool {
        self.target.as_ref() == Some(&engine.job_target()) && self.list_loaded && !self.unavailable
    }

    pub fn open_editor(&mut self, create: bool) {
        if self.pending_create.is_none() {
            self.editor = Some(Editor {
                create,
                ..Editor::default()
            });
        }
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        engine_name: &str,
        revision: u64,
        queue: &mut super::jobs::JobQueue,
        stale: bool,
    ) {
        let target = engine.job_target();
        if self.target.as_ref() != Some(&target) {
            let opened = std::mem::take(&mut self.opened);
            self.actions.close();
            let actions = std::mem::take(&mut self.actions);
            *self = Self {
                target: Some(target.clone()),
                opened,
                actions,
                ..Self::default()
            };
        }
        if let Some(result) = poll(&mut self.list_request) {
            match result {
                Ok(Inventory::Available(projects)) => {
                    self.rows = projects;
                    self.list_loaded = true;
                    self.unavailable = false;
                    self.list_error = None;
                }
                Ok(Inventory::PluginUnavailable) => {
                    self.unavailable = true;
                    self.list_loaded = false;
                }
                Err(error) => self.list_error = Some(error),
            }
        }
        if let Some(result) = poll(&mut self.pending_review) {
            self.review = Some(result);
        }
        if self.actions.tick(ui.ctx(), engine) {
            self.invalidate();
            if let Some(project) = self.selected.clone() {
                self.pending_review =
                    Some(spawn(ui, engine, move |engine| review(engine, &project)));
            }
        }
        if let Some(result) = poll(&mut self.pending_validation) {
            self.validation = Some(result);
        }
        if let Some(result) = poll(&mut self.pending_create) {
            match result {
                Ok(project) => {
                    self.editor = None;
                    self.open_project(ui, engine, project);
                }
                Err(error) => {
                    if let Some(editor) = &mut self.editor {
                        editor.error = Some(error);
                    }
                }
            }
        }
        if !stale && self.list_request.is_none()
            && (self.list_at.is_none() || (!self.unavailable && self.list_revision != revision))
        {
            let wait = self.list_at.map_or(Duration::ZERO, |time| {
                Duration::from_secs(2).saturating_sub(time.elapsed())
            });
            if wait.is_zero() {
                self.list_revision = revision;
                self.list_at = Some(Instant::now());
                self.list_request = Some(spawn(ui, engine, list));
            } else {
                ui.ctx().request_repaint_after(wait);
            }
        }
        if self.unavailable {
            frame(ui, |ui| {
                ui.colored_label(page::theme(ui).warning, "Docker Compose plugin unavailable");
                ui.label("Install or update the Docker Compose plugin on this engine’s machine, then refresh.");
            });
            return;
        }
        if self.editor.is_some() {
            self.render_editor(ui, engine, engine_name);
        }
        let mut chosen = None;
        page::resource_panes(ui, |ui, pane| match pane {
            page::Pane::List => chosen = self.projects(ui, &target),
            page::Pane::Detail => self.details(ui, engine, engine_name, stale),
        });
        if let Some(project) = chosen {
            self.select(ui, engine, project);
        }
        self.actions
            .show_confirm(ui, engine, engine_name, queue, stale);
    }

    fn open_project(&mut self, ui: &Ui, engine: &Engine, project: Project) {
        let target = engine.job_target();
        if !self
            .opened
            .iter()
            .any(|(existing, item)| *existing == target && *item == project)
        {
            self.opened.push((target, project.clone()));
        }
        self.select(ui, engine, project);
    }

    fn select(&mut self, ui: &Ui, engine: &Engine, project: Project) {
        self.logs.close();
        self.actions.close();
        self.selected = Some(project.clone());
        self.validation = None;
        self.pending_validation = None;
        self.review = None;
        self.pending_review = Some(spawn(ui, engine, move |engine| review(engine, &project)));
    }

    fn projects(&mut self, ui: &mut Ui, target: &JobTarget) -> Option<Project> {
        let mut chosen = None;
        frame(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                page::search(ui, &mut self.search, "Search projects");
                page::filter(ui, &mut self.filter, Filter::All, "All");
                page::filter(ui, &mut self.filter, Filter::Running, "Running");
                page::filter(ui, &mut self.filter, Filter::Stopped, "Stopped");
            });
            if let Some(error) = &self.list_error {
                ui.colored_label(page::theme(ui).danger, error);
            }
            if !self.list_loaded && self.list_request.is_some() {
                ui.spinner();
            }
            let query = self.search.trim().to_lowercase();
            let name_width = ui.available_width() * 0.59;
            let status_width = (ui.available_width() - name_width - 26.0).max(0.0);
            page::table_header(ui, &[("PROJECT", name_width), ("STATUS", status_width)]);
            egui::ScrollArea::vertical()
                .id_salt("compose-projects")
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    let mut index = 0;
                    let mut record =
                        |ui: &mut Ui, project: &Project, status: &str, running: Option<bool>| {
                            if (self.filter == Filter::Running && running != Some(true))
                                || (self.filter == Filter::Stopped && running != Some(false))
                                || !(project.name.contains(&query)
                                    || project.directory.to_lowercase().contains(&query))
                            {
                                return;
                            }
                            let selected = self.selected.as_ref() == Some(project);
                            let fill = if selected {
                                page::theme(ui).bg_card_active
                            } else if index % 2 == 0 {
                                page::theme(ui).bg_subtle
                            } else {
                                page::theme(ui).bg_card
                            };
                            index += 1;
                            egui::Frame::none()
                                .fill(fill)
                                .rounding(7.0)
                                .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        page::column(ui, name_width, 0.0,
                                            |ui| {
                                                let name = egui::Label::new(RichText::new(&project.name).strong())
                                                    .truncate()
                                                    .sense(egui::Sense::click());
                                                if ui.add(name).on_hover_text(&project.name).clicked() {
                                                    chosen = Some(project.clone());
                                                }
                                                ui.add(egui::Label::new(
                                                    RichText::new(&project.directory).small().color(page::theme(ui).text_muted),
                                                ).truncate()).on_hover_text(&project.directory);
                                            },
                                        );
                                        page::column(ui, status_width, 20.0, |ui| {
                                            let p = page::theme(ui);
                                            chip(ui, status, if running == Some(true) { p.success } else { p.text_muted });
                                        });
                                    });
                                });
                        };
                    for row in &self.rows {
                        record(ui, &row.project, &row.status, Some(row.running));
                    }
                    for (engine, project) in &self.opened {
                        if engine == target && !self.rows.iter().any(|row| &row.project == project)
                        {
                            record(ui, project, "Opened", None);
                        }
                    }
                    if index == 0 && self.list_loaded {
                        ui.label("No Compose projects match these filters.");
                    }
                });
        });
        chosen
    }

    fn details(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        engine_name: &str,
        stale: bool,
    ) {
        frame(ui, |ui| {
            let Some(project) = self.selected.clone() else {
                ui.label("Open or select a Compose project to review it.");
                return;
            };
            ui.label(
                RichText::new(&project.name)
                    .text_style(egui::TextStyle::Heading)
                    .strong()
                    .color(page::theme(ui).text_primary),
            );
            ui.label(RichText::new(engine_name).color(page::theme(ui).text_muted));
            for file in &project.files {
                ui.add(egui::Label::new(RichText::new(file).color(page::theme(ui).text_muted)).truncate())
                    .on_hover_text(file);
            }
            self.actions.controls(
                ui,
                engine,
                &project,
                stale,
                self.review.as_ref().and_then(|review| review.as_ref().ok()?.effective_digest),
            );
            self.actions.show_status(ui, engine, &project);
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(self.pending_review.is_none(), egui::Button::new("Review config"))
                    .on_disabled_hover_text("A config review is running.").clicked() {
                    let project = project.clone();
                    self.pending_review = Some(spawn(ui, engine, move |engine| review(engine, &project)));
                }
                if ui.add_enabled(self.pending_validation.is_none(), egui::Button::new("Validate config"))
                    .on_disabled_hover_text("Validation is running.").clicked() {
                    self.validation = None;
                    let project = project.clone();
                    self.pending_validation = Some(spawn(ui, engine, move |engine| {
                        capture(compose_query(&engine, project.docker(&engine, "config").arg("--quiet")),
                            "Compose could not validate the config. Check the YAML, required variables and related files.").map(|_| ())
                    }));
                }
                match &self.validation {
                    Some(Ok(())) => chip(ui, "Config valid", page::theme(ui).success),
                    Some(Err(error)) => { ui.colored_label(page::theme(ui).danger, error); }
                    None if self.pending_validation.is_some() => { ui.spinner(); }
                    None => {}
                }
            });
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.detail, Detail::Services, "Services");
                ui.selectable_value(&mut self.detail, Detail::Config, "Config");
                ui.selectable_value(&mut self.detail, Detail::Logs, "Logs");
            });
            if self.detail == Detail::Logs {
                let engine = engine.clone();
                self.logs.render_with(ui, stale, move |follow| {
                    super::compose_actions::logs_command(&engine, &project, follow)
                });
                return;
            }
            self.logs.close();
            egui::ScrollArea::vertical()
                .id_salt("compose-details")
                .max_height(ui.available_height())
                .show(ui, |ui| match &self.review {
                    Some(Ok(review)) if self.detail == Detail::Config => {
                        ui.horizontal_wrapped(|ui| {
                            for (name, count) in ["Services", "Images", "Volumes", "Networks"]
                                .into_iter()
                                .zip(review.summary)
                            {
                                if let Some(count) = count {
                                    chip(ui, &format!("{name} {count}"), page::theme(ui).text_muted);
                                }
                            }
                        });
                        ui.label(
                            RichText::new(
                                "Redacted config summary · variables are not interpolated",
                            )
                            .color(page::theme(ui).text_muted),
                        );
                        page::code(ui, &review.config);
                    }
                    Some(Ok(review)) => {
                        if let Some(error) = &review.status_error {
                            ui.colored_label(page::theme(ui).warning, error);
                        }
                        if review.services.is_empty() {
                            ui.label("The config has no available service definitions.");
                        } else {
                            service_rows(ui, &review.services);
                        }
                    }
                    Some(Err(error)) => {
                        ui.colored_label(page::theme(ui).danger, error);
                    }
                    None => {
                        ui.spinner();
                    }
                });
        });
    }

}

fn frame(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    egui::Frame::none()
        .fill(page::theme(ui).bg_card)
        .rounding(12.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}
