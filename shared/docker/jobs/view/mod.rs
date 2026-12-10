//! Render queued and completed Docker jobs and show the result of a read-only recheck.

mod details;
mod list;
mod reconcile;
#[cfg(test)]
mod tests;
use reconcile::start_check;

use crate::docker::{
    containers::{cell, chip, poll, spawn},
    events::EventState,
    jobs::{JobQueue, JobSnapshot, JobState, JobTarget, Probe},
    page, parse_json_lines, Engine,
};
use egui::{RichText, Ui};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::mpsc::Receiver,
    time::{Duration, SystemTime},
};

#[derive(Default, Eq, PartialEq)]
enum Filter {
    #[default]
    All,
    Active,
    Succeeded,
    Failed,
    Unknown,
}

impl Filter {
    fn matches(&self, state: JobState) -> bool {
        match self {
            Self::All => true,
            Self::Active => active(state),
            Self::Succeeded => state == JobState::Succeeded,
            Self::Failed => state == JobState::Failed,
            Self::Unknown => state == JobState::Unknown,
        }
    }
}

#[derive(Default)]
struct Check {
    epoch: u64,
    pending: Option<Receiver<Result<String, String>>>,
    result: Option<(SystemTime, String)>,
}

#[derive(Default)]
pub struct JobsView {
    filter: Filter,
    search: String,
    selected: Option<u64>,
    connection: Option<(JobTarget, u64)>,
    epoch: u64,
    checks: HashMap<u64, Check>,
}

impl JobsView {
    pub fn disconnected(&mut self) {
        self.connection = None;
    }

    pub fn reconcile(
        &mut self,
        ui: &Ui,
        jobs: &JobQueue,
        connection: Option<(&Engine, EventState)>,
    ) {
        let records = jobs.records();
        self.checks
            .retain(|id, _| records.iter().any(|job| job.snapshot().id == *id));
        for check in self.checks.values_mut() {
            if let Some(result) = poll(&mut check.pending) {
                let message = result.unwrap_or_else(|error| error);
                check.result = Some((SystemTime::now(), message));
            }
        }
        let Some((engine, events)) = connection.filter(|(_, events)| events.reachable) else {
            self.disconnected();
            return;
        };
        let target = engine.job_target();
        let identity = (target.clone(), events.connections);
        if self.connection.as_ref() != Some(&identity) {
            self.epoch = self.epoch.saturating_add(1);
            self.connection = Some(identity);
        }
        let mut slots = 3_usize.saturating_sub(
            self.checks
                .values()
                .filter(|check| check.pending.is_some())
                .count(),
        );
        for job in records.iter().rev() {
            if slots == 0 {
                break;
            }
            let snapshot = job.snapshot();
            if snapshot.target != target || snapshot.state != JobState::Unknown {
                continue;
            }
            let check = self.checks.entry(snapshot.id).or_default();
            if check.epoch != self.epoch && check.pending.is_none() {
                start_check(ui, engine, snapshot.details.probe, check, self.epoch);
                slots -= 1;
            }
        }
    }

    pub fn active_count(&self, queue: &JobQueue) -> usize {
        queue
            .records()
            .iter()
            .filter(|job| active(job.snapshot().state))
            .count()
    }

    pub fn render(&mut self, ui: &mut Ui, queue: &JobQueue, connected: Option<&Engine>) {
        if self.active_count(queue) != 0 {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        page::resource_panes(ui, |ui, pane| match pane {
            page::Pane::List => self.list(ui, queue),
            page::Pane::Detail => self.details(ui, queue, connected),
        });
    }
}

fn active(state: JobState) -> bool {
    matches!(state, JobState::Queued | JobState::Running)
}

fn state_badge(ui: &Ui, state: JobState) -> (&'static str, egui::Color32) {
    match state {
        JobState::Queued => ("Queued", page::theme(ui).text_muted),
        JobState::Running => ("Running", page::theme(ui).info),
        JobState::Succeeded => ("Succeeded", page::theme(ui).success),
        JobState::Failed => ("Failed", page::theme(ui).danger),
        JobState::Canceled => ("Canceled", page::theme(ui).text_muted),
        JobState::Unknown => ("Unknown", page::theme(ui).warning),
    }
}

fn stamp(time: Option<SystemTime>) -> String {
    time.map(|time| {
        let time: chrono::DateTime<chrono::Local> = time.into();
        time.format("%b %d, %H:%M:%S").to_string()
    })
    .unwrap_or_else(|| "—".into())
}

fn elapsed(snapshot: &JobSnapshot) -> String {
    let Some(start) = snapshot.started_at else {
        return "—".into();
    };
    let finish = snapshot.finished_at.unwrap_or_else(SystemTime::now);
    let seconds = finish.duration_since(start).unwrap_or_default().as_secs();
    if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

fn panel(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    egui::Frame::none()
        .fill(page::theme(ui).bg_card)
        .rounding(12.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}

fn tile(ui: &mut Ui, label: &str, value: &str) {
    egui::Frame::none()
        .fill(page::theme(ui).bg_subtle)
        .rounding(7.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.label(RichText::new(label).color(page::theme(ui).text_muted));
            ui.label(RichText::new(value).color(page::theme(ui).text_primary));
        });
}
