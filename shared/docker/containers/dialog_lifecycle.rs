//! Review container lifecycle actions and recheck their state before dispatch.

use super::{
    dialog_remove, dialog_rename,
    lifecycle_backend::{actions, dependencies, submit, verify_review, Action, Review},
};
use crate::docker::{
    jobs::{Job, JobQueue, JobState},
    page, valid_container_id, Engine,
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
    jobs: Vec<Record>,
    error: Option<String>,
}

struct Record {
    job: Job,
    previous: JobState,
    notification: Option<String>,
}

impl Lifecycle {
    pub fn clear_review(&mut self) {
        self.review = None;
        self.error = None;
    }

    pub(super) fn take_completed(&mut self, engine: &Engine) -> bool {
        let target = engine.job_target();
        let mut completed = false;
        for record in &mut self.jobs {
            let snapshot = record.job.snapshot();
            if snapshot.target == target {
                completed |= active(record.previous) && !active(snapshot.state);
                record.previous = snapshot.state;
            }
        }
        self.jobs
            .retain(|record| active(record.previous) || record.notification.is_some());
        completed
    }

    pub(in crate::docker) fn take_notification(&mut self) -> Option<(String, bool)> {
        self.jobs.iter_mut().find_map(|record| {
            let (status, is_error) = match record.job.snapshot().state {
                JobState::Queued | JobState::Running => return None,
                JobState::Succeeded => ("succeeded.", false),
                JobState::Failed => ("failed. See Jobs for details.", true),
                JobState::Canceled => ("was canceled.", false),
                JobState::Unknown => (
                    "has an unknown outcome. Check the engine before retrying.",
                    true,
                ),
            };
            let action = record.notification.take()?;
            Some((format!("{action} {status}"), is_error))
        })
    }

    fn latest(&self, engine: &Engine) -> Option<crate::docker::jobs::JobSnapshot> {
        let target = engine.job_target();
        self.jobs
            .iter()
            .rev()
            .map(|record| record.job.snapshot())
            .find(|job| job.target == target)
    }

    pub(super) fn controls(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        details: &Value,
        stale: bool,
        captions: bool,
    ) {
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
        // This toolbar is laid out from the trailing edge of the header.
        if available.contains(&Action::Stop) {
            let icon = crate::lucide::STOP_FILLED;
            let label = if captions {
                format!("{icon}  Stop")
            } else {
                icon.into()
            };
            let button = egui::Button::new(RichText::new(label).color(egui::Color32::WHITE))
                .fill(p.danger)
                .stroke(egui::Stroke::NONE)
                .rounding(100.0)
                .min_size(egui::Vec2::splat(ui.spacing().interact_size.y));
            if ui
                .add_enabled(!busy && !stale, crate::docker::page::focus_button(button))
                .on_hover_text("Stop container")
                .on_disabled_hover_text(reason)
                .clicked()
            {
                requested = Some(Action::Stop);
            }
        }
        if available
            .iter()
            .any(|action| matches!(action, Action::Rename | Action::Remove))
        {
            ui.menu_button("⋯", |ui| {
                for &action in available
                    .iter()
                    .filter(|action| matches!(action, Action::Rename | Action::Remove))
                {
                    if ui
                        .add_enabled(!busy && !stale, egui::Button::new(action.label()))
                        .on_disabled_hover_text(reason)
                        .clicked()
                    {
                        requested = Some(action);
                        ui.close_menu();
                    }
                }
            })
            .response
            .on_hover_text("More container actions");
        }
        for &action in available.iter().rev() {
            let (icon, fill, text) = match action {
                Action::Restart => (crate::lucide::REFRESH_CW, p.info_subtle, p.info),
                Action::Pause => (crate::lucide::PAUSE, p.bg_button, p.text_primary),
                Action::Unpause => (crate::lucide::PLAY, p.bg_button, p.text_primary),
                Action::Start => (crate::lucide::PLAY_FILLED, p.accent, p.accent_text),
                _ => continue,
            };
            let label = if captions {
                format!("{icon}  {}", action.label())
            } else {
                icon.into()
            };
            let button = egui::Button::new(RichText::new(label).color(text))
                .fill(fill)
                .rounding(100.0)
                .min_size(egui::Vec2::splat(ui.spacing().interact_size.y));
            if ui
                .add_enabled(!busy && !stale, crate::docker::page::focus_button(button))
                .on_hover_text(action.label())
                .on_disabled_hover_text(reason)
                .clicked()
            {
                requested = Some(action);
            }
        }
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
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        details: Option<&Value>,
        queue: &mut JobQueue,
        stale: bool,
    ) {
        let busy = self.latest(engine).is_some_and(|job| active(job.state));
        let Some(review) = self.review.as_mut() else {
            return;
        };
        let verification = if stale {
            Err("Wait for a fresh container inspection.".into())
        } else {
            details
                .ok_or_else(|| "Wait for container details.".to_owned())
                .and_then(|details| verify_review(review, details))
        };
        let label = review.action.label();
        let mut close = false;
        page::dialog(
            ui.ctx(),
            "docker-container-lifecycle-confirm",
            &format!("{label} container"),
        )
        .show(ui.ctx(), |ui| {
            page::dialog_style(ui);
            ui.label(RichText::new(&review.name).strong());
            ui.colored_label(page::theme(ui).text_muted, engine_name);
            for dependency in &review.dependencies {
                ui.label(dependency);
            }
            let valid = match review.action {
                Action::Remove => {
                    dialog_remove::render(ui);
                    true
                }
                Action::Rename => dialog_rename::render(ui, &mut review.rename_to, &review.name),
                _ => true,
            };
            if let Err(error) = &verification {
                ui.colored_label(page::theme(ui).warning, error);
            }
            if let Some(error) = &self.error {
                ui.colored_label(page::theme(ui).danger, error);
            }
            ui.horizontal(|ui| {
                close = ui.button("Cancel").clicked();
                let button = if matches!(review.action, Action::Stop | Action::Remove) {
                    egui::Button::new(label).fill(page::theme(ui).danger_subtle)
                } else {
                    page::primary(ui, label)
                };
                if ui
                    .add_enabled(
                        valid && !busy && verification.is_ok(),
                        page::focus_button(button),
                    )
                    .on_disabled_hover_text(
                        verification
                            .as_ref()
                            .err()
                            .map(String::as_str)
                            .unwrap_or("Wait for the current job or enter a valid new name."),
                    )
                    .clicked()
                {
                    match submit(engine, queue, review) {
                        Ok(job) => {
                            self.jobs.push(Record {
                                job,
                                previous: JobState::Queued,
                                notification: Some(format!("{label} {}", review.name)),
                            });
                            close = true;
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
            });
        });
        if close {
            self.clear_review();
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
            jobs: vec![Record {
                job,
                previous: JobState::Queued,
                notification: Some("Stop fixture".into()),
            }],
            ..Default::default()
        };
        assert!(!lifecycle.take_completed(&other));
        assert!(lifecycle.take_completed(&target));
        assert!(!lifecycle.take_completed(&target));
        assert_eq!(
            lifecycle.take_notification(),
            Some(("Stop fixture failed. See Jobs for details.".into(), true))
        );
        assert!(lifecycle.take_notification().is_none());
    }
}
