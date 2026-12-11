//! Coordinate the volumes inventory and its action dialogs.

mod actions;
mod backend;
mod dialog_confirm;
mod dialog_create;
mod dialog_remove;
mod tab_overview;
#[cfg(test)]
mod tests;
mod view;

use backend::*;

use super::{
    containers::{cell, chip},
    ui_kit::requests::Read,
    jobs::{Job, JobEngine, JobQueue, JobState, JobTarget, Preflight},
    page, parse_json_lines, Engine,
};
use egui::{RichText, Ui};
use serde::Deserialize;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Default, PartialEq)]
enum Filter {
    #[default]
    All,
    InUse,
    Unused,
}

enum Form {
    Create(String),
    Remove(Details),
}

struct Record {
    job: Job,
    prior: JobState,
}

#[derive(Default)]
pub struct Volumes {
    target: Option<JobTarget>,
    current: Option<Inventory>,
    pending: Option<Read<Inventory>>,
    list_error: Option<String>,
    revision: u64,
    refreshed: Option<Instant>,
    search: String,
    filter: Filter,
    visible: page::FilteredIndex<Filter>,
    selected: Option<String>,
    inspected: Option<Result<Inspection, String>>,
    inspecting: Option<Read<Inspection>>,
    resume_inspection: bool,
    measure: Option<Read<String>>,
    measured: Option<Result<String, String>>,
    form: Option<Form>,
    form_error: Option<String>,
    records: Vec<Record>,
}

impl Volumes {
    pub fn count(&self, engine: &Engine) -> Option<usize> {
        if self.target.as_ref() != Some(&engine.job_target()) {
            return None;
        }
        self.current.as_ref().map(|inventory| inventory.rows.len())
    }

    pub fn invalidate(&mut self) {
        self.refreshed = None;
    }

    pub(super) fn pause_reads(&mut self) {
        if self.pending.take().is_some() {
            self.invalidate();
        }
        self.resume_inspection |= self.inspecting.take().is_some();
        self.measure = None;
    }

    pub fn close_form(&mut self) {
        self.form = None;
        self.form_error = None;
    }

    pub fn open_create(&mut self, engine: &Engine) {
        self.switch_target(engine.job_target());
        self.form = Some(Form::Create(String::new()));
        self.form_error = None;
    }

    fn switch_target(&mut self, target: JobTarget) {
        if self.target.as_ref() != Some(&target) {
            let records = std::mem::take(&mut self.records);
            *self = Self {
                target: Some(target),
                records,
                ..Self::default()
            };
        }
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        engine_name: &str,
        revision: u64,
        queue: &mut JobQueue,
        stale: bool,
        tabs: Option<egui::Rect>,
    ) -> Option<String> {
        let target = engine.job_target();
        self.switch_target(target.clone());
        let mut changed = false;
        let mut busy = false;
        let mut latest = None;
        for record in &mut self.records {
            let job = record.job.snapshot();
            if job.target != target {
                continue;
            }
            if matches!(job.state, JobState::Queued | JobState::Running) {
                busy = true;
            } else if job.state != record.prior {
                changed = true;
            }
            record.prior = job.state;
            latest = Some(job);
        }
        if changed {
            self.invalidate();
        }
        if let Some(job) = latest {
            let state = match job.state {
                JobState::Queued => "Queued",
                JobState::Running => "Running",
                JobState::Succeeded => "Succeeded",
                JobState::Failed => "Failed",
                JobState::Canceled => "Canceled",
                JobState::Unknown => "Outcome unknown. Refresh before retrying.",
            };
            ui.label(format!("Volume {} · {state}", job.operation));
            if job.state == JobState::Failed {
                ui.colored_label(page::theme(ui).danger, if job.output.trim().is_empty() {
                    "Docker refused the volume operation. Refresh and check the volume and its attachments."
                } else { job.output.trim() });
            }
        }
        if let Some(result) = Read::poll(&mut self.pending) {
            match result {
                Ok(inventory) => {
                    if let Some(name) = self.selected.clone() {
                        if inventory.rows.iter().any(|row| row.name == name) {
                            if !stale && self.inspecting.is_none() {
                                self.select(ui, engine, name);
                            }
                        } else {
                            self.selected = None;
                            self.inspected = None;
                            self.inspecting = None;
                            self.resume_inspection = false;
                            self.measure = None;
                            self.measured = None;
                            if matches!(self.form, Some(Form::Remove(_))) {
                                self.close_form();
                            }
                        }
                    }
                    self.current = Some(inventory);
                    self.visible.invalidate();
                    self.list_error = None;
                }
                Err(error) => self.list_error = Some(error),
            }
        }
        if !stale && std::mem::take(&mut self.resume_inspection) {
            if let Some(name) = self.selected.clone() {
                self.select(ui, engine, name);
            }
        }
        if let Some(result) = Read::poll(&mut self.inspecting) {
            if let Some((old, new)) = self
                .inspected
                .as_ref()
                .and_then(|entry| entry.as_ref().ok())
                .zip(result.as_ref().ok())
            {
                if old.volume.created != new.volume.created
                    || old.volume.mountpoint != new.volume.mountpoint
                    || old.volume.driver != new.volume.driver
                {
                    self.measure = None;
                    self.measured = None;
                }
            }
            self.inspected = Some(result);
        }
        if !stale
            && self.pending.is_none()
            && (self.refreshed.is_none() || self.revision != revision)
        {
            let wait = self.refreshed.map_or(Duration::ZERO, |last| {
                Duration::from_secs(2).saturating_sub(last.elapsed())
            });
            if wait.is_zero() {
                self.refreshed = Some(Instant::now());
                self.revision = revision;
                self.pending = Some(Read::start(ui, engine, read_inventory));
            } else {
                ui.ctx().request_repaint_after(wait);
            }
        }

        let (mut selection, mut focus) = (None, None);
        page::resource_panes(ui, tabs, |ui, pane| match pane {
            page::Pane::List => selection = self.list(ui, stale),
            page::Pane::Detail => focus = self.details(ui, engine, engine_name, stale || busy),
        });
        if let Some(name) = selection {
            self.close_form();
            self.select(ui, engine, name);
        }
        self.confirm(ui, engine, engine_name, queue, stale || busy);
        focus
    }

    fn select(&mut self, ui: &Ui, engine: &Engine, name: String) {
        if self.selected.as_deref() != Some(&name) {
            self.inspected = None;
            self.measure = None;
            self.measured = None;
        }
        self.selected = Some(name.clone());
        self.resume_inspection = false;
        self.inspecting = Some(Read::start(ui, engine, move |engine, cancel| {
            inspect(engine, &name, Some(cancel))
        }));
    }
}
