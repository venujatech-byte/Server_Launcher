use super::{
    jobs::{JobEngine, JobOutput, JobQueue, JobState},
    Engine,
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

struct Review {
    action: Action,
    id: String,
    name: String,
    rename_to: String,
    dependencies: Vec<String>,
}

#[derive(Default)]
pub struct Lifecycle {
    review: Option<Review>,
    jobs: Vec<super::jobs::Job>,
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
            ui.label(format!("{} · {status}", job.operation));
        }
        if busy {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        if let Some(error) = &self.error {
            ui.colored_label(super::page::theme(ui).danger, error);
        }
        if id.len() != 64 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) || name.is_empty() {
            return changed;
        }
        let available = actions(state);
        let p = super::page::theme(ui);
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
                        rename_to: String::new(),
                        dependencies: dependencies(details),
                    });
                }
            }
        });
        let Some(review) = self.review.as_mut() else {
            return changed;
        };
        if review.id != id || review.name != name || !available.contains(&review.action) || stale {
            self.review = None;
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
                super::page::theme(ui).warning,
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
                match queue.submit(
                    job_engine,
                    "container",
                    &args,
                    Duration::from_secs(120),
                    JobOutput::Hidden,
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
}
