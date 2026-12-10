//! Draws disk usage and the confirmed build-cache cleanup review.

use crate::docker::{containers::{cell, poll}, jobs::{Job, JobQueue, JobState}, page, Engine};
use egui::{RichText, Ui};
use std::time::Duration;
use super::{backend::{count, readable_size, submit, Usage}, Maintenance};

impl Maintenance {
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
