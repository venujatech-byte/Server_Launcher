//! Review container lifecycle actions and recheck their state before dispatch.

use super::{
    dialog_remove, dialog_rename,
    lifecycle_backend::{actions, dependencies, submit, verify_review, Action, Review},
};
use crate::docker::{
    jobs::{Job, JobQueue, JobState},
    valid_container_id, Engine,
};
use egui::{RichText, Ui};
use serde_json::Value;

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
    jobs: Vec<(Job, JobState)>,
    error: Option<String>,
}

impl Lifecycle {
    pub fn clear_review(&mut self) {
        self.review = None;
        self.error = None;
    }

    pub(super) fn take_completed(&mut self, engine: &Engine) -> bool {
        let target = engine.job_target();
        let mut completed = false;
        for (job, previous) in &mut self.jobs {
            let snapshot = job.snapshot();
            if snapshot.target == target {
                completed |= active(*previous) && !active(snapshot.state);
                *previous = snapshot.state;
            }
        }
        completed
    }

    fn latest(&self, engine: &Engine) -> Option<crate::docker::jobs::JobSnapshot> {
        let target = engine.job_target();
        self.jobs
            .iter()
            .rev()
            .map(|(job, _)| job.snapshot())
            .find(|job| job.target == target)
    }

    pub(super) fn controls(&mut self, ui: &mut Ui, engine: &Engine, details: &Value, stale: bool) {
        let id = details["Id"].as_str().unwrap_or_default();
        let name = details["Name"]
            .as_str()
            .unwrap_or_default()
            .trim_start_matches('/');
        let state = details["State"]["Status"].as_str().unwrap_or_default();
        let busy = self.latest(engine).is_some_and(|job| active(job.state));
        if !valid_container_id(id) || name.is_empty() {
            return;
        }
        let available = actions(state);
        let p = crate::docker::page::theme(ui);
        let reason = if stale {
            "Refresh the inventory before changing this container."
        } else {
            "A job is already running on this engine."
        };
        let mut requested = None;
        ui.horizontal_wrapped(|ui| {
            for &action in available {
                let (icon, fill, text) = match action {
                    Action::Restart => (crate::lucide::REFRESH_CW, p.info_subtle, p.info),
                    Action::Pause | Action::Unpause => (crate::lucide::PAUSE, p.bg_button, p.text_primary),
                    Action::Start => (crate::lucide::PLAY_FILLED, p.accent, p.accent_text),
                    _ => continue,
                };
                let button = egui::Button::new(RichText::new(format!("{icon}  {}", action.label())).color(text))
                    .fill(fill).rounding(100.0);
                if ui.add_enabled(!busy && !stale, crate::docker::page::focus_button(button))
                    .on_disabled_hover_text(reason).clicked() {
                    requested = Some(action);
                }
            }
            if available.iter().any(|action| matches!(action, Action::Rename | Action::Remove)) {
                ui.menu_button("⋯", |ui| {
                    for &action in available.iter().filter(|action| matches!(action, Action::Rename | Action::Remove)) {
                        if ui.add_enabled(!busy && !stale, egui::Button::new(action.label()))
                            .on_disabled_hover_text(reason).clicked() {
                            requested = Some(action);
                            ui.close_menu();
                        }
                    }
                }).response.on_hover_text("More container actions");
            }
            if available.contains(&Action::Stop) {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let caption = format!("{}  Stop", crate::lucide::STOP_FILLED);
                    let button = egui::Button::new(RichText::new(caption).strong().color(egui::Color32::WHITE))
                        .fill(p.danger).stroke(egui::Stroke::NONE).rounding(100.0);
                    if ui.add_enabled(!busy && !stale, crate::docker::page::focus_button(button))
                        .on_disabled_hover_text(reason).clicked() {
                        requested = Some(Action::Stop);
                    }
                });
            }
        });
        if let Some(action) = requested {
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

    pub fn render(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        engine_name: &str,
        details: &Value,
        queue: &mut JobQueue,
        stale: bool,
    ) {
        let latest = self.latest(engine);
        let busy = latest.as_ref().is_some_and(|job| active(job.state));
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
        if let Some(error) = &self.error {
            ui.colored_label(crate::docker::page::theme(ui).danger, error);
        }
        let name = details["Name"]
            .as_str()
            .unwrap_or_default()
            .trim_start_matches('/');
        let Some(review) = self.review.as_mut() else {
            return;
        };
        if stale {
            self.review = None;
            return;
        }
        if let Err(error) = verify_review(review, details) {
            self.review = None;
            self.error = Some(error);
            ui.ctx().request_repaint();
            return;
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
                    Ok(job) => self.jobs.push((job, JobState::Queued)),
                    Err(error) => self.error = Some(error),
                }
                close = true;
            }
        });
        if close {
            self.review = None;
        }
    }
}

fn active(state: JobState) -> bool {
    matches!(state, JobState::Queued | JobState::Running)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docker::{
        jobs::{JobEngine, JobOutput},
        EngineTarget,
    };
    use std::{sync::mpsc, time::Duration};

    #[test]
    fn lifecycle_completion_is_consumed_once_by_its_engine() {
        let target = EngineTarget::new("fixture").unwrap();
        let mut queue = JobQueue::default();
        let (notify, wakes) = mpsc::channel();
        queue.wake_on_change(move || {
            let _ = notify.send(());
        });
        let job = queue
            .submit_checked(
                JobEngine::Local(&target),
                "container",
                &["stop", "--", &"a".repeat(64)],
                Duration::from_secs(1),
                JobOutput::Hidden,
                Some(Box::new(|| {
                    Err("Fixture stops before running Docker.".into())
                })),
            )
            .unwrap();
        while job.snapshot().state != JobState::Failed {
            wakes.recv_timeout(Duration::from_secs(2)).unwrap();
        }

        let target = Engine::Local(target);
        let other = Engine::Local(EngineTarget::new("other").unwrap());
        let mut lifecycle = Lifecycle {
            jobs: vec![(job, JobState::Queued)],
            ..Default::default()
        };
        assert!(!lifecycle.take_completed(&other));
        assert!(lifecycle.take_completed(&target));
        assert!(!lifecycle.take_completed(&target));
    }
}
