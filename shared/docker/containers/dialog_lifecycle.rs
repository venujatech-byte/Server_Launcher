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
    pub(super) fn label(self) -> &'static str {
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

    pub(super) fn busy(&self, engine: &Engine) -> bool {
        self.latest(engine).is_some_and(|job| active(job.state))
    }

    pub(super) fn review_action(
        &mut self,
        details: &Value,
        action: Action,
    ) -> Result<(), &'static str> {
        let id = details["Id"].as_str().unwrap_or_default();
        let name = details["Name"]
            .as_str()
            .unwrap_or_default()
            .trim_start_matches('/');
        let state = details["State"]["Status"].as_str().unwrap_or_default();
        if !valid_container_id(id) || name.is_empty() || !actions(state).contains(&action) {
            return Err("This action is no longer available for the container.");
        }
        self.error = None;
        self.review = Some(Review {
            action,
            id: id.into(),
            name: name.into(),
            state: state.into(),
            rename_to: String::new(),
            dependencies: dependencies(details),
        });
        Ok(())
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
        let title = format!("{label} container");
        let p = page::theme(ui);
        let destructive = matches!(review.action, Action::Stop | Action::Remove);
        let icon = match review.action {
            Action::Start | Action::Unpause => crate::lucide::PLAY,
            Action::Stop => crate::lucide::STOP_FILLED,
            Action::Restart => crate::lucide::REFRESH_CW,
            Action::Pause => crate::lucide::PAUSE,
            Action::Rename => crate::lucide::PENCIL,
            Action::Remove => crate::lucide::TRASH,
        };
        let width = crate::docker::ui_kit::form_width(ui.ctx(), 304.0);
        page::dialog(ui.ctx(), "docker-container-lifecycle-confirm", &title)
            .title_bar(false)
            .default_width(width)
            .default_height(0.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .frame(
                egui::Frame::window(&ui.ctx().style())
                    .fill(p.bg_card)
                    .rounding(12.0)
                    .inner_margin(12.0),
            )
            .show(ui.ctx(), |ui| {
                page::match_widgets(ui);
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.colored_label(if destructive { p.danger } else { p.info }, icon);
                    ui.label(RichText::new(&title).heading().strong());
                });
                ui.add(egui::Label::new(RichText::new(engine_name).color(p.text_muted)).truncate())
                    .on_hover_text(engine_name);
                egui::Frame::none()
                    .fill(p.bg_input)
                    .rounding(6.0)
                    .inner_margin(6.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(
                            egui::Label::new(RichText::new(&review.name).monospace()).truncate(),
                        )
                        .on_hover_text(&review.name);
                    });
                for dependency in &review.dependencies {
                    ui.add(
                        egui::Label::new(RichText::new(dependency).small().color(p.text_muted))
                            .truncate(),
                    )
                    .on_hover_text(dependency);
                }
                let valid = match review.action {
                    Action::Remove => {
                        dialog_remove::render(ui);
                        true
                    }
                    Action::Rename => {
                        dialog_rename::render(ui, &mut review.rename_to, &review.name)
                    }
                    _ => true,
                };
                if let Err(error) = &verification {
                    ui.colored_label(page::theme(ui).warning, error);
                }
                if let Some(error) = &self.error {
                    ui.colored_label(page::theme(ui).danger, error);
                }
                ui.add_space(4.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 26.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        let button = egui::Button::new(RichText::new(label).strong().color(
                            if destructive {
                                egui::Color32::WHITE
                            } else {
                                p.accent_text
                            },
                        ))
                        .fill(if destructive { p.danger } else { p.accent })
                        .stroke(egui::Stroke::NONE)
                        .rounding(6.0)
                        .min_size(egui::vec2(66.0, 26.0));
                        if ui
                            .add_enabled(
                                valid && !busy && verification.is_ok(),
                                page::focus_button(button),
                            )
                            .on_disabled_hover_text(
                                verification.as_ref().err().map(String::as_str).unwrap_or(
                                    "Wait for the current job or enter a valid new name.",
                                ),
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
                        close |= ui
                            .add(page::focus_button(
                                egui::Button::new("Cancel")
                                    .fill(p.bg_button)
                                    .stroke(egui::Stroke::NONE)
                                    .rounding(6.0)
                                    .min_size(egui::vec2(66.0, 26.0)),
                            ))
                            .clicked()
                            || ui.input(|input| input.key_pressed(egui::Key::Escape));
                    },
                );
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
mod tests;
