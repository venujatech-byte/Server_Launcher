//! Show per-engine disk usage and confirm scoped cleanup.

use super::{
    containers::{cell, poll, spawn},
    jobs::{Job, JobEngine, JobOutput, JobQueue, JobState, JobTarget},
    page, parse_formatted_bytes, parse_json_lines, Engine,
};
use egui::{RichText, Ui};
use serde::Deserialize;
use serde_json::Value;
use std::{sync::mpsc::Receiver, time::Duration};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Usage {
    #[serde(rename = "Type")]
    kind: String,
    total_count: Value,
    active: Value,
    size: String,
    reclaimable: String,
}

struct Report {
    rows: Vec<Usage>,
    prune_support: Result<(), String>,
}

fn report(engine: Engine) -> Result<Report, String> {
    let output = engine.read("system", &["df", "--format", "{{json .}}"])?;
    let rows: Vec<Usage> = parse_json_lines(&output)?
        .into_iter()
        .map(|item| {
            serde_json::from_value(item)
                .map_err(|_| "Docker returned unreadable disk usage.".to_owned())
        })
        .collect::<Result<_, _>>()?;
    if rows.is_empty() {
        return Err("Docker returned no disk usage rows.".into());
    }
    let prune_support = require_filtered_prune(&engine);
    Ok(Report { rows, prune_support })
}

fn require_filtered_prune(engine: &Engine) -> Result<(), String> {
    let help = engine
        .read("buildx", &["prune", "--help"])
        .map_err(|_| "Build cache cleanup requires Docker Buildx on this machine.".to_owned())?;
    if !help.contains("--filter") {
        return Err("Update Docker Buildx to use filtered cache cleanup on this machine.".into());
    }
    Ok(())
}

fn count(value: &Value) -> String {
    value
        .as_u64()
        .or_else(|| value.as_str()?.parse().ok())
        .map_or("Unavailable".into(), |value| value.to_string())
}

fn readable_size(raw: &str) -> &str {
    let value = raw.split_once(" (").map_or(raw, |(value, _)| value);
    if parse_formatted_bytes(value).value.is_some() {
        raw
    } else {
        "Unavailable"
    }
}

fn cache_filter(days: u16) -> Option<String> {
    (1..=365)
        .contains(&days)
        .then(|| format!("until={}h", u32::from(days) * 24))
}

fn prune_args(filter: &str) -> [&str; 6] {
    [
        "prune",
        "--builder",
        "default",
        "--filter",
        filter,
        "--force",
    ]
}

pub struct Maintenance {
    open: bool,
    target: Option<JobTarget>,
    pending: Option<Receiver<Result<Report, String>>>,
    report: Option<Result<Report, String>>,
    days: u16,
    confirm: Option<u16>,
    error: Option<String>,
    jobs: Vec<Job>,
}

impl Default for Maintenance {
    fn default() -> Self {
        Self {
            open: false,
            target: None,
            pending: None,
            report: None,
            days: 7,
            confirm: None,
            error: None,
            jobs: Vec::new(),
        }
    }
}

impl Maintenance {
    pub fn close(&mut self) {
        self.open = false;
        self.confirm = None;
        self.error = None;
    }

    pub fn open(&mut self, ui: &Ui, engine: &Engine) {
        self.open = true;
        self.confirm = None;
        self.target = Some(engine.job_target());
        self.request(ui, engine);
    }

    fn request(&mut self, ui: &Ui, engine: &Engine) {
        self.report = None;
        self.pending = Some(spawn(ui, engine, report));
    }

    pub fn render(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        stale: bool,
        queue: &mut JobQueue,
    ) {
        let target = engine.job_target();
        if !self.open || self.target.as_ref() != Some(&target) {
            return;
        }
        if let Some(result) = poll(&mut self.pending) {
            self.report = Some(result);
        }
        let latest = self
            .jobs
            .iter()
            .rev()
            .map(Job::snapshot)
            .find(|job| job.target == target);
        let busy = latest
            .as_ref()
            .is_some_and(|job| matches!(job.state, JobState::Running | JobState::Queued));
        if busy {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        let mut close = false;
        let mut refresh = false;
        let mut submitted = None;
        page::dialog(ui.ctx(), "docker-maintenance", "Disk Usage & Maintenance")
            .default_width(550.0)
            .vscroll(true)
            .show(ui.ctx(), |ui| {
                page::dialog_style(ui);
                ui.label(RichText::new(engine_name).color(page::theme(ui).text_muted));
                if ui.add_enabled(self.pending.is_none() && !stale, egui::Button::new("Refresh usage")).clicked() {
                    refresh = true;
                    self.confirm = None;
                }
                if let Some(job) = &latest {
                    let status = match job.state {
                        JobState::Queued => "Cache cleanup queued.",
                        JobState::Running => "Pruning build cache…",
                        JobState::Succeeded => "Cache cleanup succeeded. Refresh usage for updated totals.",
                        JobState::Failed => "Cache cleanup failed. See Jobs for details.",
                        JobState::Canceled => "Cache cleanup canceled.",
                        JobState::Unknown => "Cleanup outcome unknown. Refresh usage and check Jobs.",
                    };
                    ui.label(status);
                }
                let mut can_prune = false;
                match &self.report {
                    Some(Ok(report)) => {
                        table(ui, &report.rows);
                        can_prune = report.prune_support.is_ok();
                        if let Err(reason) = &report.prune_support {
                            ui.colored_label(page::theme(ui).warning, reason);
                        }
                    }
                    Some(Err(error)) => { ui.colored_label(page::theme(ui).danger, error); }
                    None => { ui.spinner(); }
                }
                ui.add_space(7.0);
                ui.label(RichText::new("Build cache cleanup").strong());
                if let Some(days) = self.confirm {
                    ui.label(format!("Scope: reclaimable cache on this engine’s default builder that has not been used in the last {days} days."));
                    ui.label("Images, containers, networks, and volumes are kept. Future builds may take longer.");
                    if let Some(error) = &self.error { ui.colored_label(page::theme(ui).danger, error); }
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Back").clicked() { self.confirm = None; self.error = None; }
                        if ui.add_enabled(can_prune && !stale && !busy, egui::Button::new("Confirm cache cleanup"))
                            .on_disabled_hover_text("Wait for the engine connection and any cleanup job.").clicked() {
                            match submit(queue, engine, days) {
                                Ok(job) => { submitted = Some(job); self.confirm = None; self.error = None; }
                                Err(error) => self.error = Some(error),
                            }
                        }
                    });
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Cache age filter");
                        ui.add(egui::DragValue::new(&mut self.days).range(1..=365).suffix(" days"));
                        if ui.add_enabled(can_prune && !stale && !busy, egui::Button::new("Review cleanup"))
                            .on_disabled_hover_text("An online Buildx engine and a disk usage report are required.").clicked() {
                            self.confirm = Some(self.days);
                        }
                    });
                }
                if ui.button("Close").clicked() { close = true; }
            });
        if let Some(job) = submitted {
            self.jobs.push(job);
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        if refresh {
            self.request(ui, engine);
        }
        if close {
            self.close();
        }
    }
}

fn submit(queue: &mut JobQueue, engine: &Engine, days: u16) -> Result<Job, String> {
    let filter = cache_filter(days).ok_or("Choose a cache age from 1 to 365 days.")?;
    let target = engine.clone();
    let check = Box::new(move || require_filtered_prune(&target));
    queue
        .submit_checked(
            match engine {
                Engine::Local(target) => JobEngine::Local(target),
                Engine::Remote(engine) => JobEngine::Ssh(engine),
            },
            "buildx",
            &prune_args(&filter),
            Duration::from_secs(300),
            JobOutput::Redact(Vec::new()),
            Some(check),
        )
        .map_err(|error| error.to_string())
}

fn table(ui: &mut Ui, rows: &[Usage]) {
    let available = ui.available_width().max(230.0);
    let widths = [
        available * 0.23,
        available * 0.12,
        available * 0.12,
        available * 0.16,
        available * 0.24,
    ];
    ui.horizontal_wrapped(|ui| {
        for (width, title) in
            widths
                .into_iter()
                .zip(["TYPE", "TOTAL", "ACTIVE", "SIZE", "RECLAIMABLE"])
        {
            cell(ui, title, width, page::theme(ui).text_muted);
        }
    });
    egui::ScrollArea::vertical()
        .id_salt("docker-disk-usage")
        .max_height(175.0)
        .show(ui, |ui| {
            for (index, row) in rows.iter().enumerate() {
                egui::Frame::none()
                    .fill(if index % 2 == 0 {
                        page::theme(ui).bg_subtle
                    } else {
                        page::theme(ui).bg_card
                    })
                    .rounding(6.0)
                    .inner_margin(4.0)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            let total = count(&row.total_count);
                            let active = count(&row.active);
                            let values = [
                                row.kind.as_str(),
                                &total,
                                &active,
                                readable_size(&row.size),
                                readable_size(&row.reclaimable),
                            ];
                            for (width, value) in widths.into_iter().zip(values) {
                                cell(ui, value, width, page::theme(ui).text_primary);
                            }
                        });
                    });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_has_a_bounded_age_and_only_targets_build_cache() {
        assert_eq!(cache_filter(7).as_deref(), Some("until=168h"));
        assert!(cache_filter(0).is_none());
        assert!(cache_filter(366).is_none());
        assert_eq!(
            prune_args("until=168h"),
            [
                "prune",
                "--builder",
                "default",
                "--filter",
                "until=168h",
                "--force"
            ]
        );
    }

    #[test]
    fn disk_usage_accepts_docker_counts_and_preserves_valid_sizes() {
        assert_eq!(count(&serde_json::json!("4")), "4");
        assert_eq!(count(&serde_json::json!(0)), "0");
        assert_eq!(readable_size("43.1MB (20%)"), "43.1MB (20%)");
        assert_eq!(readable_size("unknown"), "Unavailable");
    }
}
