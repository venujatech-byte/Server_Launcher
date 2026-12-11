//! List containers and coordinate Overview, Logs, Stats, and Exec for the selected one.

pub(super) mod dialog_create_container;
pub(super) mod create_backend;
pub(super) mod dialog_lifecycle;
pub(super) mod tab_logs;
pub(super) mod tab_stats;
pub(super) mod tab_exec;
pub(super) mod preview;

mod backend;
mod dialog_remove;
mod dialog_rename;
mod exec_backend;
mod lifecycle_backend;
mod logs_backend;
mod stats_backend;
mod details;
mod tab_overview;
mod view;
#[cfg(test)]
mod tests;

pub(super) use super::ui_kit::{cell, chip};
use backend::Container;
use super::Engine;
use egui::Ui;
use std::sync::mpsc::{self, Receiver, TryRecvError};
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
        if lifecycle.take_completed(engine) {
            self.invalidate();
        }
        if let Some(result) = poll(&mut self.inventory) {
            match result {
                Ok(rows) => {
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
                self.inventory = Some(spawn(ui, engine, backend::inventory));
            } else {
                ui.ctx().request_repaint_after(delay);
            }
        }

        let mut chosen = None;
        super::page::resource_panes(ui, |ui, pane| match pane {
            super::page::Pane::List => chosen = self.list(ui, stale),
            super::page::Pane::Detail => {
                self.details(ui, engine, lifecycle, queue, engine_name, stale);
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
        self.detail = Some(spawn(ui, engine, move |engine| backend::inspect(&engine, &id)));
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
    let worker = std::thread::Builder::new()
        .name("docker-containers".into())
        .spawn(move || {
            let _ = tx.send(run(engine));
            context.request_repaint();
        });
    if worker.is_err() {
        ui.ctx().request_repaint();
    }
    rx
}
