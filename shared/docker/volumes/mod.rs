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
    ui_kit::{requests::{refresh_due, Read}, UsageFilter},
    jobs::{Job, JobQueue, JobState, JobTarget, Mutations, Preflight},
    page, Engine, FormattedValue,
};
use egui::{RichText, Ui};
use serde::Deserialize;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

enum Form {
    Create(String),
    Remove(Details),
}

#[derive(Default)]
pub struct Volumes {
    target: Option<JobTarget>,
    current: Option<Inventory>,
    pending: Option<Read<Inventory>>,
    list_error: Option<String>,
    refreshed: Option<(Instant, u64)>,
    search: String,
    filter: UsageFilter,
    visible: page::FilteredIndex<UsageFilter>,
    selected: Option<String>,
    inspected: Option<Result<Inspection, String>>,
    inspecting: Option<Read<Inspection>>,
    resume_inspection: bool,
    measure: Option<Read<FormattedValue<u64>>>,
    measured: Option<Result<FormattedValue<u64>, String>>,
    form: Option<Form>,
    form_error: Option<String>,
    records: Mutations,
}

impl Volumes {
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
        let update = self.records.poll(&target);
        let busy = update.busy;
        if let Some(job) = update.latest {
            let state = job.state.label("Outcome unknown. Refresh before retrying.");
            ui.label(format!("Volume {} · {state}", job.operation));
            if job.state == JobState::Failed {
                ui.colored_label(page::theme(ui).danger, if job.output.trim().is_empty() {
                    "Docker refused the volume operation. Refresh and check the volume and its attachments."
                } else { job.output.trim() });
            }
        }
        if update.changed {
            self.invalidate();
        }
        if let Some(result) = Read::poll(&mut self.pending) {
            match result {
                Ok(inventory) => {
                    if let Some(name) = self.selected.clone() {
                        if inventory.rows.iter().any(|row| row.name == name) {
                            if !stale && self.inspecting.is_none() {
                                let attachments = inventory.attachments_for(&name).map(<[_]>::to_vec);
                                self.select(ui, engine, name, attachments);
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
                self.select(ui, engine, name, None);
            }
        }
        if let Some(result) = Read::poll(&mut self.inspecting) {
            self.accept_inspection(result);
        }
        if !stale && self.pending.is_none()
            && refresh_due(ui, &mut self.refreshed, revision, Duration::from_secs(2))
        {
            self.pending = Some(Read::start(ui, engine, read_inventory));
        }

        let (mut selection, mut focus) = (None, None);
        page::resource_panes(ui, tabs, |ui, pane| match pane {
            page::Pane::List => selection = self.list(ui, stale),
            page::Pane::Detail => focus = self.details(ui, engine, engine_name, stale || busy),
        });
        if let Some(name) = selection {
            self.close_form();
            self.select(ui, engine, name, None);
        }
        self.confirm(ui, engine, engine_name, queue, stale || busy);
        focus
    }

    fn accept_inspection(&mut self, result: Result<Inspection, String>) {
        if !matches!((&self.inspected, &result), (Some(Ok(old)), Ok(new))
            if actions::same_identity(&old.volume, &new.volume))
        {
            self.measure = None;
            self.measured = None;
        }
        self.inspected = Some(result);
    }

    fn select(&mut self, ui: &Ui, engine: &Engine, name: String, attachments: Option<Vec<Attachment>>) {
        if self.selected.as_deref() != Some(&name) {
            self.inspected = None;
            self.measure = None;
            self.measured = None;
        }
        self.selected = Some(name.clone());
        self.resume_inspection = false;
        self.inspecting = Some(Read::start(ui, engine, move |engine, cancel| {
            // Only the inventory that triggered this refresh may supply attachments.
            match attachments {
                Some(attachments) => Ok(Inspection { volume: inspect_details(&engine, &name, Some(cancel))?, attachments }),
                None => inspect(engine, &name, Some(cancel)),
            }
        }));
    }
}
