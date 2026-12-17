//! Wire Compose inventory, review, actions, and logs into the resource page.

pub(super) mod actions;
mod config_model;
mod details;
mod dialog_project;
mod tab_config;
mod tab_logs;
mod tab_services;
mod view;
mod ports;
mod projects;
mod review;
mod transport;
#[cfg(test)]
mod tests;

pub(super) use review::{effective_config_digest, observed_project_status};
pub(super) use transport::compose_command;

use projects::{list, rows, valid_name, Inventory, ProjectRow};
use review::{review, Review};
use transport::compose_query;

use super::{
    containers::chip,
    jobs::JobTarget,
    page, DockerCommand, Engine,
    ui_kit::requests::{refresh_due, Read as PendingRead},
};
use egui::{RichText, Ui};
use serde::Deserialize;
use serde_json::json;
use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct Project {
    pub(super) name: String,
    pub(super) directory: String,
    pub(super) files: Vec<String>,
}

#[derive(Clone, Copy, Default, PartialEq)]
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
    visible: page::FilteredIndex<Filter>,
    list_request: Option<PendingRead<Inventory>>,
    pub(super) list_error: Option<String>,
    list_loaded: bool,
    unavailable: bool,
    list_at: Option<(Instant, u64)>,
    filter: Filter,
    search: String,
    selected: Option<Project>,
    editor: Option<Editor>,
    pending_create: Option<PendingRead<Project>>,
    review: Option<Result<Review, String>>,
    pending_review: Option<PendingRead<Review>>,
    resume_review: bool,
    validation: Option<Result<(), String>>,
    pending_validation: Option<PendingRead<()>>,
    detail: Detail,
    actions: super::compose_actions::Actions,
    logs: super::logs::Logs,
}

impl Compose {
    pub fn invalidate(&mut self) {
        self.list_at = None;
    }

    pub(super) fn pause_reads(&mut self) {
        self.close_editor();
        if self.list_request.take().is_some() {
            self.invalidate();
        }
        self.resume_review |= self.pending_review.take().is_some();
        self.pending_validation = None;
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

    fn switch_target(&mut self, target: &JobTarget) {
        if self.target.as_ref() != Some(target) {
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
    }

    pub(super) fn review_folder(&mut self, engine: &Engine, directory: String, file: &str) {
        self.switch_target(&engine.job_target());
        if self.pending_create.is_some() { return; }
        self.close_editor();
        let folder = directory.trim_end_matches(['/', '\\']);
        let name = folder.rsplit(['/', '\\']).next().unwrap_or_default().to_ascii_lowercase();
        let files = if file.is_empty() {
            String::new()
        } else if matches!(engine, Engine::Local(_)) {
            Path::new(&directory).join(file).to_string_lossy().into_owned()
        } else {
            format!("{folder}/{file}")
        };
        self.editor = Some(Editor {
            name: if valid_name(&name, false) { name } else { String::new() },
            directory, files, ..Editor::default()
        });
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        engine_name: &str,
        revision: u64,
        queue: &mut super::jobs::JobQueue,
        stale: bool,
        tabs: Option<egui::Rect>,
    ) {
        let target = engine.job_target();
        self.switch_target(&target);
        if let Some(result) = PendingRead::poll(&mut self.list_request) {
            match result {
                Ok(Inventory::Available(projects)) => {
                    self.rows = projects;
                    self.visible.invalidate();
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
        if let Some(result) = PendingRead::poll(&mut self.pending_review) {
            self.review = Some(result);
        }
        if !stale {
            let completed = self.actions.tick(&target);
            if completed {
                self.invalidate();
            }
            if std::mem::take(&mut self.resume_review) || completed {
                if let Some(project) = self.selected.clone() {
                    self.request_review(ui, engine, project);
                }
            }
        }
        if let Some(result) = PendingRead::poll(&mut self.pending_validation) {
            self.validation = Some(result);
        }
        let create_result = if stale { None } else { PendingRead::poll(&mut self.pending_create) };
        if let Some(result) = create_result {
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
            && (!self.unavailable || self.list_at.is_none())
            && refresh_due(ui, &mut self.list_at, revision, Duration::from_secs(2))
        {
            self.list_request = Some(PendingRead::start(ui, engine, list));
        }
        if self.unavailable {
            page::panel(ui, |ui| {
                ui.colored_label(page::theme(ui).warning, "Docker Compose plugin unavailable");
                ui.label("Install or update the Docker Compose plugin on this engine’s machine, then refresh.");
            });
            return;
        }
        if self.editor.is_some() {
            self.render_editor(ui, engine, engine_name, stale);
        }
        let mut chosen = None;
        page::resource_panes(ui, tabs, |ui, pane| match pane {
            page::Pane::List => chosen = self.projects(ui, &target, stale),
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
            self.visible.invalidate();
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
        self.request_review(ui, engine, project);
    }

    fn request_review(&mut self, ui: &Ui, engine: &Engine, project: Project) {
        self.resume_review = false;
        self.pending_review = Some(PendingRead::start(ui, engine, move |engine, cancel| {
            review(engine, &project, cancel)
        }));
    }
}
