//! Coordinate the networks inventory and its action dialogs.

mod actions;
mod dialog_confirm;
mod dialog_connect;
mod dialog_create;
mod dialog_disconnect;
mod dialog_remove;
mod backend;
mod tab_overview;
mod view;
#[cfg(test)]
mod tests;

use backend::*;

use super::{
    containers::{cell, chip},
    ui_kit::requests::Read,
    jobs::{Job, JobEngine, JobOutput, JobQueue, JobState, JobTarget, Preflight},
    page, parse_json_lines, Engine,
};
use egui::{RichText, Ui};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Default, PartialEq)]
enum Filter {
    #[default]
    All,
    Compose,
    System,
}

#[derive(Clone)]
enum Action {
    Create {
        name: String,
    },
    Remove {
        network: Network,
    },
    Connect {
        network: Network,
        container: Option<(String, String)>,
    },
    Disconnect {
        network: Network,
        container: (String, String),
    },
}

impl Action {
    fn title(&self) -> &'static str {
        match self {
            Self::Create { .. } => "Create Network",
            Self::Remove { .. } => "Remove Network",
            Self::Connect { .. } => "Connect Container",
            Self::Disconnect { .. } => "Disconnect Container",
        }
    }
}

struct Record {
    job: Job,
    prior: JobState,
}

#[derive(Default)]
pub struct Networks {
    target: Option<JobTarget>,
    inventory: Option<Inventory>,
    pending: Option<Read<Inventory>>,
    refreshed: Option<Instant>,
    revision: u64,
    error: Option<String>,
    search: String,
    filter: Filter,
    visible: page::FilteredIndex<Filter>,
    selected: Option<String>,
    form: Option<Action>,
    form_error: Option<String>,
    records: Vec<Record>,
}

impl Networks {
    pub fn count(&self, engine: &Engine) -> Option<usize> {
        (self.target.as_ref() == Some(&engine.job_target()))
            .then(|| {
                self.inventory
                    .as_ref()
                    .map(|inventory| inventory.networks.len())
            })
            .flatten()
    }

    pub fn invalidate(&mut self) {
        self.refreshed = None;
    }

    pub(super) fn pause_reads(&mut self) {
        if self.pending.take().is_some() {
            self.invalidate();
        }
    }

    pub fn close_form(&mut self) {
        self.form = None;
        self.form_error = None;
    }

    pub fn open_create(&mut self, engine: &Engine) {
        self.switch_target(engine.job_target());
        self.open(Action::Create {
            name: String::new(),
        });
    }

    fn open(&mut self, form: Action) {
        self.form = Some(form);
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
        let mut busy = false;
        let mut changed = false;
        let mut latest = None;
        for record in &mut self.records {
            let job = record.job.snapshot();
            if job.target != target {
                continue;
            }
            if matches!(job.state, JobState::Queued | JobState::Running) {
                busy = true;
            } else if record.prior != job.state {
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
                JobState::Unknown => "Outcome unknown. Refresh before trying again.",
            };
            ui.label(format!("Network {} · {state}", job.operation));
            if job.state == JobState::Failed {
                ui.colored_label(page::theme(ui).danger, if job.output.trim().is_empty() {
                    "Docker refused the network operation. Refresh and check the selected network and container."
                } else { job.output.trim() });
            }
        }
        if let Some(result) = Read::poll(&mut self.pending) {
            match result {
                Ok(inventory) => {
                    if self.selected.as_ref().is_some_and(|id| {
                        !inventory.networks.iter().any(|network| &network.id == id)
                    }) {
                        self.selected = None;
                        self.close_form();
                    }
                    self.inventory = Some(inventory);
                    self.visible.invalidate();
                    self.error = None;
                }
                Err(error) => self.error = Some(error),
            }
        }
        if !stale && self.pending.is_none() && (self.refreshed.is_none() || self.revision != revision) {
            let delay = self.refreshed.map_or(Duration::ZERO, |time| {
                Duration::from_secs(2).saturating_sub(time.elapsed())
            });
            if delay.is_zero() {
                self.refreshed = Some(Instant::now());
                self.revision = revision;
                self.pending = Some(Read::start(ui, engine, inventory));
            } else {
                ui.ctx().request_repaint_after(delay);
            }
        }

        let blocked = stale || busy || self.error.is_some();
        let (mut selection, mut action, mut focus) = (None, None, None);
        page::resource_panes(ui, tabs, |ui, pane| match pane {
            page::Pane::List => selection = self.list(ui),
            page::Pane::Detail => (action, focus) = self.details(ui, blocked),
        });
        if let Some(id) = selection {
            if self.selected.as_deref() != Some(&id) {
                self.close_form();
            }
            self.selected = Some(id);
        }
        if let Some(action) = action {
            self.open(action);
        }
        self.confirm(ui, engine, engine_name, queue, blocked);
        focus
    }

}
