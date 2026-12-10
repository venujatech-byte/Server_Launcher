//! Review container lifecycle actions and recheck their state before dispatch.

use crate::docker::{
    jobs::{JobEngine, JobOutput, JobQueue, JobState},
    parse_inspect, valid_container_id, Engine,
};
use egui::{RichText, Ui};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Start,
    Stop,
    Restart,
    Pause,
    Unpause,
    Rename,
    Remove,
}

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

    fn command(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Pause => "pause",
            Self::Unpause => "unpause",
            Self::Rename => "rename",
            Self::Remove => "rm",
        }
    }
}

fn actions(state: &str) -> &'static [Action] {
    use Action::*;
    match state {
        "running" => &[Stop, Restart, Pause, Rename],
        "paused" => &[Unpause, Rename],
        "created" | "exited" => &[Start, Rename, Remove],
        "dead" => &[Remove],
        _ => &[],
    }
}

fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

#[derive(Clone)]
struct Review {
    action: Action,
    id: String,
    name: String,
    state: String,
    rename_to: String,
    dependencies: Vec<String>,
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
        if review.action == Action::Remove {
            ui.colored_label(
                crate::docker::page::theme(ui).warning,
                "Removing the container deletes its writable layer. Volumes are kept.",
            );
        }
        if review.action == Action::Rename {
            ui.add(
                egui::TextEdit::singleline(&mut review.rename_to).hint_text("New container name"),
            );
        }
        let valid = review.action != Action::Rename
            || (valid_name(&review.rename_to) && review.rename_to != name);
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
                let mut args = vec![review.action.command(), "--", review.id.as_str()];
                if review.action == Action::Rename {
                    args.push(&review.rename_to);
                }
                let job_engine = match engine {
                    Engine::Local(target) => JobEngine::Local(target),
                    Engine::Remote(engine) => JobEngine::Ssh(engine),
                };
                let target = engine.clone();
                let expected = review.clone();
                let check = Box::new(move || {
                    let inspect = target
                        .read("container", &["inspect", "--", &expected.id])
                        .and_then(|output| parse_inspect(&output))
                        .map_err(|_| {
                            "Could not verify the reviewed container. Refresh and try again."
                                .to_owned()
                        })?;
                    let details = inspect
                        .first()
                        .ok_or("The reviewed container is no longer available.")?;
                    verify_review(&expected, details)
                });
                match queue.submit_checked(
                    job_engine,
                    "container",
                    &args,
                    Duration::from_secs(120),
                    JobOutput::Hidden,
                    Some(check),
                ) {
                    Ok(job) => {
                        self.jobs.push(job);
                        self.busy = true;
                        ui.ctx().request_repaint_after(Duration::from_millis(250));
                    }
                    Err(error) => self.error = Some(error.to_string()),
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

fn verify_review(review: &Review, details: &Value) -> Result<(), String> {
    let name = details["Name"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches('/');
    let state = details["State"]["Status"].as_str().unwrap_or_default();
    if details["Id"].as_str() != Some(review.id.as_str())
        || name != review.name
        || state != review.state
        || !actions(state).contains(&review.action)
        || dependencies(details) != review.dependencies
    {
        return Err("The container or its attachments changed. Review the action again.".into());
    }
    Ok(())
}

fn dependencies(details: &Value) -> Vec<String> {
    let mut result = Vec::new();
    if let Some(project) = details["Config"]["Labels"]["com.docker.compose.project"].as_str() {
        result.push(format!("Compose project: {project}"));
    }
    if let Some(networks) = details["NetworkSettings"]["Networks"].as_object() {
        if !networks.is_empty() {
            result.push(format!(
                "Networks: {}",
                networks.keys().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    if let Some(mounts) = details["Mounts"].as_array() {
        let volumes = mounts
            .iter()
            .filter_map(|mount| mount["Name"].as_str())
            .collect::<Vec<_>>();
        if !volumes.is_empty() {
            result.push(format!("Volumes: {}", volumes.join(", ")));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_actions_follow_inspected_state_and_names_cannot_be_options() {
        assert!(!actions("running").contains(&Action::Remove));
        assert!(actions("exited").contains(&Action::Remove));
        assert!(actions("paused").contains(&Action::Unpause));
        assert!(!valid_name("--force"));
        assert!(!valid_name("my container"));
        assert!(valid_name("my-container.1"));
    }

    #[test]
    fn queued_action_requires_the_confirmed_identity_state_and_dependencies() {
        let id = "a".repeat(64);
        let mut details = serde_json::json!({
            "Id": id,
            "Name": "/fixture",
            "State": { "Status": "exited" },
            "Mounts": [{ "Name": "fixture-data" }]
        });
        let review = Review {
            action: Action::Remove,
            id,
            name: "fixture".into(),
            state: "exited".into(),
            rename_to: String::new(),
            dependencies: dependencies(&details),
        };
        assert!(verify_review(&review, &details).is_ok());
        details["State"]["Status"] = "running".into();
        assert!(verify_review(&review, &details).is_err());
        details["State"]["Status"] = "exited".into();
        details["Mounts"] = serde_json::json!([]);
        assert!(verify_review(&review, &details).is_err());
        details["Mounts"] = serde_json::json!([{ "Name": "fixture-data" }]);
        details["Name"] = "/other".into();
        assert!(verify_review(&review, &details).is_err());
    }
}
