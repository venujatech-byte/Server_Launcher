//! List containers and coordinate Overview, Logs, Stats, and Exec for the selected one.

pub(super) mod create_backend;
pub(super) mod dialog_create_container;
pub(super) mod dialog_lifecycle;
pub(super) mod preview;
pub(super) mod tab_exec;
pub(super) mod tab_logs;
pub(super) mod tab_stats;

mod backend;
mod details;
mod dialog_remove;
mod dialog_rename;
mod exec_backend;
mod lifecycle_backend;
mod lifecycle_controls;
mod log_entry;
mod log_model;
mod log_view;
mod logs_backend;
mod row_menu;
mod stats_backend;
mod stats_charts;
mod tab_overview;
#[cfg(test)]
mod tests;
mod view;

use super::ui_kit::requests::Read;
pub(super) use super::ui_kit::requests::{poll, spawn};
pub(super) use super::ui_kit::{cell, chip};
use super::Engine;
use backend::Container;
use egui::Ui;
use lifecycle_backend::Action;
use std::time::{Duration, Instant};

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

enum RowAction {
    Show(DetailTab),
    Review(Action),
    SshTerminal,
}

#[derive(Default)]
pub struct Containers {
    filter: Filter,
    search: String,
    rows: Vec<Container>,
    running_count: usize,
    stopped_count: usize,
    visible: super::page::FilteredIndex<Filter>,
    public_visible: bool,
    inventory: Option<Read<Vec<Container>>>,
    inventory_error: Option<String>,
    selected: Option<String>,
    overview: Option<Result<serde_json::Value, String>>,
    detail: Option<Read<serde_json::Value>>,
    resume_detail: bool,
    row_review: Option<Action>,
    row_action_error: Option<String>,
    last_refresh: Option<Instant>,
    revision: u64,
    tab: DetailTab,
    stats: super::stats::Stats,
    exec: super::exec::Exec,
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
        self.row_review = None;
        self.row_action_error = None;
        self.preview.close();
        self.exec.close();
        self.stats.close();
        self.logs.close();
        self.recent_logs.close();
    }

    pub fn invalidate(&mut self) {
        self.last_refresh = None;
    }

    pub(super) fn pause_reads(&mut self) {
        if self.inventory.take().is_some() {
            self.invalidate();
        }
        if self.detail.take().is_some() {
            self.resume_detail = true;
            self.row_review = None;
        }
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
        tabs: Option<egui::Rect>,
    ) {
        if stale {
            self.preview.close();
        }
        if lifecycle.take_completed(engine) {
            self.invalidate();
        }
        if let Some(result) = Read::poll(&mut self.inventory) {
            match result {
                Ok(rows) => {
                    self.running_count = rows.iter().filter(|row| row.state == "running").count();
                    self.stopped_count = rows.iter().filter(|row| row.is_stopped()).count();
                    self.rows = rows;
                    self.visible.invalidate();
                    self.inventory_error = None;
                    if let Some(id) = self.selected.clone() {
                        if self.rows.iter().any(|row| row.id == id) {
                            if !stale && self.detail.is_none() {
                                self.select(ui, engine, id);
                            }
                        } else {
                            self.close_streams();
                            self.selected = None;
                            self.detail = None;
                            self.resume_detail = false;
                            self.overview = None;
                        }
                    }
                }
                Err(error) => self.inventory_error = Some(error),
            }
        }
        if !stale && std::mem::take(&mut self.resume_detail) {
            if let Some(id) = self.selected.clone() {
                self.select(ui, engine, id);
            }
        }
        if let Some(result) = Read::poll(&mut self.detail) {
            self.preview.reconcile(result.as_ref().ok());
            if let Some(action) = self.row_review.take() {
                if stale || self.inventory_error.is_some() || lifecycle.busy(engine) {
                    self.row_action_error =
                        Some("Wait for the engine and any container job, then try again.".into());
                } else if let Ok(details) = &result {
                    self.row_action_error = if details["Id"].as_str() == self.selected.as_deref() {
                        lifecycle
                            .review_action(details, action)
                            .err()
                            .map(str::to_owned)
                    } else {
                        Some("Docker returned details for a different container.".into())
                    };
                }
            }
            self.overview = Some(result);
        }

        if !stale
            && self.inventory.is_none()
            && (self.last_refresh.is_none() || revision != self.revision)
        {
            let delay = self
                .last_refresh
                .map(|time| Duration::from_secs(1).saturating_sub(time.elapsed()))
                .unwrap_or_default();
            if delay.is_zero() {
                self.revision = revision;
                self.last_refresh = Some(Instant::now());
                self.inventory = Some(Read::start(ui, engine, backend::inventory));
            } else {
                ui.ctx().request_repaint_after(delay);
            }
        }

        let mut chosen = None;
        let remote = matches!(engine, Engine::Remote(_));
        super::page::resource_panes(ui, tabs, |ui, pane| match pane {
            super::page::Pane::List => {
                chosen = self.list(ui, stale, lifecycle.busy(engine), remote)
            }
            super::page::Pane::Detail => {
                self.details(ui, engine, lifecycle, queue, engine_name, stale);
            }
        });
        if let Some((id, action)) = chosen {
            self.row_review = None;
            self.row_action_error = None;
            match action {
                RowAction::Show(tab) => {
                    self.tab = tab;
                    if self.selected.as_deref() != Some(&id) {
                        lifecycle.clear_review();
                        self.select(ui, engine, id);
                    }
                }
                RowAction::Review(action) => {
                    lifecycle.clear_review();
                    self.tab = DetailTab::Overview;
                    self.select(ui, engine, id);
                    self.row_review = Some(action);
                }
                RowAction::SshTerminal => {
                    self.row_action_error =
                        exec_backend::exec_command(engine.target(), &id, "", "", "/bin/sh", None)
                            .and_then(|command| exec_backend::open(engine, command))
                            .err();
                }
            }
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn view_container(&mut self, ui: &Ui, engine: &Engine, id: String) {
        self.close_streams();
        self.tab = DetailTab::Overview;
        self.select(ui, engine, id);
    }

    fn select(&mut self, ui: &Ui, engine: &Engine, id: String) {
        if self.selected.as_deref() != Some(&id) {
            self.close_streams();
            self.overview = None;
        }
        self.selected = Some(id.clone());
        self.resume_detail = false;
        self.detail = Some(Read::start(ui, engine, move |engine, cancel| {
            backend::inspect(&engine, &id, cancel)
        }));
    }
}
