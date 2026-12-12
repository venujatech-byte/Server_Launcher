//! Render queued and completed Docker jobs and show the result of a read-only recheck.

mod details;
mod list;
mod output;
mod reconcile;
#[cfg(test)]
mod tests;
use reconcile::start_check;

use crate::docker::{
    containers::chip,
    ui_kit::requests::Read,
    jobs::{JobQueue, JobSnapshot, JobState, JobTarget, Probe},
    page, parse_json_lines, Engine,
};
use egui::{RichText, Ui};
use serde::Deserialize;
use std::{
    collections::HashMap,
    time::{Duration, SystemTime},
};

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum Filter {
    #[default]
    All,
    Active,
    Done,
    Failed,
    Unknown,
}

impl Filter {
    fn matches(&self, state: JobState) -> bool {
        match self {
            Self::All => true,
            Self::Active => active(state),
            Self::Done => matches!(state, JobState::Succeeded | JobState::Canceled),
            Self::Failed => state == JobState::Failed,
            Self::Unknown => state == JobState::Unknown,
        }
    }
}

#[derive(Default)]
struct Check {
    epoch: u64,
    pending: Option<Read<String>>,
    result: Option<(SystemTime, String)>,
}

#[derive(Default)]
pub struct JobsView {
    filter: Filter,
    visible: page::FilteredIndex<Filter>,
    list_revision: u64,
    selected: Option<u64>,
    connection: Option<(JobTarget, u64)>,
    epoch: u64,
    checks: HashMap<u64, Check>,
    check_revision: Option<u64>,
    raw_output: bool,
    output_report: Option<output::OutputReport>,
    errors_only: bool,
    save_error: Option<(u64, String)>,
}

impl JobsView {
    pub fn pause_reads(&mut self) {
        if self.check_revision.take().is_none() {
            return;
        }
        for check in self.checks.values_mut() {
            if check.pending.take().is_some() {
                check.epoch = 0;
            }
        }
    }

    pub fn disconnected(&mut self) {
        if self.connection.take().is_some() {
            self.pause_reads();
        }
    }

    pub fn reconcile(
        &mut self,
        ui: &Ui,
        jobs: &JobQueue,
        engine: &Engine,
        connections: u64,
    ) {
        let target = engine.job_target();
        let identity = (target.clone(), connections);
        if self.connection.as_ref() != Some(&identity) {
            self.disconnected();
            self.epoch = self.epoch.saturating_add(1);
            self.connection = Some(identity);
        }
        let revision = jobs.revision();
        let mut rescan = self.check_revision != Some(revision);
        for check in self.checks.values_mut() {
            if let Some(result) = Read::poll(&mut check.pending) {
                rescan = true; // A free slot can start another queued check.
                let message = result.unwrap_or_else(|error| error);
                check.result = Some((SystemTime::now(), message));
            }
        }
        if !rescan {
            return;
        }
        let records = jobs.records();
        if self.check_revision != Some(revision) && !self.checks.is_empty() {
            let ids: std::collections::HashSet<_> = records.iter()
                .map(|job| job.data.lock().unwrap().id)
                .collect();
            self.checks.retain(|id, _| ids.contains(id));
        }
        self.check_revision = Some(revision);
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
            let snapshot = job.data.lock().unwrap();
            if snapshot.target != target || snapshot.state != JobState::Unknown {
                continue;
            }
            let check = self.checks.entry(snapshot.id).or_default();
            if check.epoch != self.epoch && check.pending.is_none() {
                let probe = snapshot.details.probe.clone();
                drop(snapshot);
                start_check(ui, engine, probe, check, self.epoch);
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

    pub fn render(
        &mut self,
        ui: &mut Ui,
        queue: &mut JobQueue,
        connected: Option<&Engine>,
        machine: Option<&str>,
        builds: &crate::docker::builds::Builds,
        tabs: Option<egui::Rect>,
    ) -> Option<u64> {
        let mut rebuild = None;
        page::resource_panes(ui, tabs, |ui, pane| {
            let Some(machine) = machine else {
                if pane == page::Pane::List {
                    page::panel(ui, |ui| {
                        ui.label("Select a PC to see its Docker jobs.");
                    });
                }
                return;
            };
            match pane {
                page::Pane::List => self.list(ui, queue, machine),
                page::Pane::Detail => rebuild = self.details(ui, queue, connected, builds, machine),
            }
        });
        rebuild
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

fn job_badge_label(state: JobState, label: &str) -> String {
    match state {
        JobState::Failed => format!("{}  {label}", crate::lucide::X),
        JobState::Succeeded => format!("{}  {label}", crate::lucide::CHECK),
        _ => label.to_owned(),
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
    let Some(finish) = snapshot
        .finished_at
        .or_else(|| active(snapshot.state).then(SystemTime::now))
    else {
        return "—".into();
    };
    let seconds = finish.duration_since(start).unwrap_or_default().as_secs();
    if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}
