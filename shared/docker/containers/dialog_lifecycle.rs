//! Review container lifecycle actions and recheck their state before dispatch.

use super::{
    dialog_remove, dialog_rename,
    lifecycle_backend::{actions, dependencies, submit, verify_review, Action, Review},
};
use crate::docker::{
    jobs::{JobQueue, JobState},
    valid_container_id, Engine,
};
use egui::{RichText, Ui};
use serde_json::Value;
use std::time::Duration;

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Stop => "Stop",
            Self::Restart => "Restart",
            Self::Pause => "Pause",
            Self::Unpause => "Unpause",
            Self::Rename => "Rename",
            Self::Remove => "Remove",
        }
    }
}

#[derive(Default)]
pub struct Lifecycle {
    review: Option<Review>,
    jobs: Vec<crate::docker::jobs::Job>,
    error: Option<String>,
    busy: bool,
}

impl Lifecycle {
    pub fn clear_review(&mut self) {
        self.review = None;
        self.error = None;
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        engine_name: &str,
        details: &Value,
        queue: &mut JobQueue,
        stale: bool,
    ) -> bool {
        let id = details["Id"].as_str().unwrap_or_default();
        let name = details["Name"]
            .as_str()
            .unwrap_or_default()
            .trim_start_matches('/');
        let state = details["State"]["Status"].as_str().unwrap_or_default();
        let target = engine.job_target();
        let latest = self
            .jobs
            .iter()
            .rev()
            .map(|job| job.snapshot())
            .find(|job| job.target == target);
        let busy = latest
            .as_ref()
            .is_some_and(|job| matches!(job.state, JobState::Queued | JobState::Running));
        let was_busy = std::mem::replace(&mut self.busy, busy);
        let changed = was_busy && !busy;
        if let Some(job) = &latest {
            let status = match job.state {
                JobState::Queued => "Queued",
                JobState::Running => "Running",
                JobState::Succeeded => "Succeeded",
                JobState::Failed => "Failed",
                JobState::Canceled => "Canceled",
                JobState::Unknown => {
                    "Outcome unknown. Refresh and check the engine before retrying."
                }
            };
            ui.label(format!("{} · {status}", job.details.label));
            if job.state == JobState::Failed && !job.output.trim().is_empty() {
                ui.colored_label(crate::docker::page::theme(ui).danger, job.output.trim());
            }
        }
        if busy {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        if let Some(error) = &self.error {
            ui.colored_label(crate::docker::page::theme(ui).danger, error);
        }
        if !valid_container_id(id) || name.is_empty() {
            return changed;
        }
        let available = actions(state);
        let p = crate::docker::page::theme(ui);
        ui.horizontal_wrapped(|ui| {
            for &action in available {
                let (fill, text) = match action {
                    Action::Stop => (p.danger, egui::Color32::WHITE),
                    Action::Restart => (p.info_subtle, p.info),
                    Action::Start => (p.accent, p.accent_text),
                    _ => (p.bg_button, p.text_secondary),
                };
                let button = egui::Button::new(RichText::new(action.label()).color(text))
                    .fill(fill)
                    .stroke(egui::Stroke::NONE)
                    .rounding(8.0);
                if ui
                    .add_enabled(!busy && !stale, button)
                    .on_disabled_hover_text(if stale {
                        "Refresh the inventory before changing this container."
                    } else {
                        "A job is already running on this engine."
                    })
                    .clicked()
                {
                    self.error = None;
                    self.review = Some(Review {
                        action,
                        id: id.into(),
                        name: name.into(),
                        state: state.into(),
                        rename_to: String::new(),
                        dependencies: dependencies(details),
                    });
                }
            }
        });
        let Some(review) = self.review.as_mut() else {
            return changed;
        };
        if stale {
            self.review = None;
            return changed;
        }
        if let Err(error) = verify_review(review, details) {
            self.review = None;
            self.error = Some(error);
            ui.ctx().request_repaint();
            return changed;
        }

        ui.label(
            RichText::new(format!(
                "{} {} on {engine_name}",
                review.action.label(),
                review.name
            ))
            .strong(),
        );
        for dependency in &review.dependencies {
            ui.label(dependency);
        }
        let valid = match review.action {
            Action::Remove => {
                dialog_remove::render(ui);
                true
            }
            Action::Rename => dialog_rename::render(ui, &mut review.rename_to, name),
            _ => true,
        };
        let mut close = false;
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                close = true;
            }
            if ui
                .add_enabled(
                    valid && !busy,
                    egui::Button::new(format!("Confirm {}", review.action.label().to_lowercase())),
                )
                .on_disabled_hover_text(
                    "Enter a different name using letters, digits, dots, underscores, or hyphens.",
                )
                .clicked()
            {
                match submit(engine, queue, review) {
                    Ok(job) => {
                        self.jobs.push(job);
                        self.busy = true;
                        ui.ctx().request_repaint_after(Duration::from_millis(250));
                    }
                    Err(error) => self.error = Some(error),
                }
                close = true;
            }
        });
        if close {
            self.review = None;
        }
        changed
    }
}
