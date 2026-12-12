//! Review and queue Compose operations against a specific project.

mod dialog_confirm;
mod dialog_down;
mod dialog_up;
mod preflight;
use preflight::{footprint, verify_managed_assets, Footprint};
pub(in crate::docker) use preflight::{logs_command, verified_container_ids};

use crate::docker::{
    compose::{capture, compose_command, effective_config_digest, Project},
    ui_kit::requests::Read,
    jobs::{Job, JobQueue, JobState, JobTarget},
    page, parse_json_lines, Engine,
};
use egui::{RichText, Ui};
use serde::Deserialize;
use std::{collections::HashMap, process::Command, time::Duration};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Action {
    Build,
    Pull,
    Up,
    Stop,
    Restart,
    Down,
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Build => "Build",
            Self::Pull => "Pull",
            Self::Up => "Up",
            Self::Stop => "Stop",
            Self::Restart => "Restart",
            Self::Down => "Down",
        }
    }

    fn command(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Pull => "pull",
            Self::Up => "up",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Down => "down",
        }
    }

    fn needs_containers(self) -> bool {
        matches!(self, Self::Stop | Self::Restart | Self::Down)
    }
}

#[derive(Default)]
struct Options {
    volumes: bool,
    orphans: bool,
    reuse: bool,
}

fn docker(
    engine: &Engine,
    project: &Project,
    action: Action,
    options: &Options,
) -> crate::docker::DockerCommand {
    let mut docker = project.docker(engine, action.command());
    if action == Action::Up {
        docker = docker.args(["--detach", "--remove-orphans=false"]);
    }
    if action == Action::Down {
        docker = docker
            .arg(if options.volumes {
                "--volumes=true"
            } else {
                "--volumes=false"
            })
            .arg(if options.orphans {
                "--remove-orphans=true"
            } else {
                "--remove-orphans=false"
            });
    }
    docker
}

struct Confirm {
    action: Action,
    project: Project,
    effective_digest: [u8; 32],
    check: Option<Read<Footprint>>,
    result: Option<Result<Footprint, String>>,
    options: Options,
    error: Option<String>,
}

struct Record {
    job: Job,
    pending: bool,
}

#[derive(Default)]
pub(in crate::docker) struct Actions {
    confirm: Option<Confirm>,
    records: HashMap<JobTarget, HashMap<Project, Record>>,
}

impl Actions {
    pub fn close(&mut self) {
        self.confirm = None;
    }

    pub fn controls(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        project: &Project,
        stale: bool,
        reviewed: Option<[u8; 32]>,
    ) {
        let in_flight = self.records.get(&engine.job_target())
            .is_some_and(|projects| projects.values().any(|record| record.pending));
        let reason = if stale {
            Some("Wait for the engine connection before changing the project.")
        } else if in_flight {
            Some("Wait for the Compose job on this engine to finish.")
        } else if reviewed.is_none() {
            Some("Validate and review the Compose config before making changes.")
        } else {
            None
        };
        let p = page::theme(ui);
        let mut action_button = |ui: &mut Ui, action: Action| {
            let (icon, fill, color) = match action {
                Action::Up => (crate::lucide::PLAY_FILLED, p.accent, p.accent_text),
                Action::Stop => (
                    crate::lucide::STOP_FILLED,
                    p.bg_button.lerp_to_gamma(p.warning, 0.14),
                    p.warning,
                ),
                Action::Restart => (crate::lucide::REFRESH_CW, p.bg_button, p.text_primary),
                Action::Down => (crate::lucide::POWER, p.danger_subtle, p.danger),
                Action::Build => (crate::lucide::BOX, p.bg_button, p.text_primary),
                Action::Pull => (crate::lucide::DOWNLOAD, p.bg_button, p.text_primary),
            };
            let button = egui::Button::new(
                RichText::new(format!("{icon}  {}", action.label())).color(color),
            )
            .fill(fill)
            .stroke(egui::Stroke::NONE)
            .rounding(100.0);
            if ui
                .add_enabled(reason.is_none(), page::focus_button(button))
                .on_disabled_hover_text(reason.unwrap_or_default())
                .clicked()
            {
                if let Some(effective_digest) = reviewed {
                    let probe = project.clone();
                    self.confirm = Some(Confirm {
                        action,
                        project: project.clone(),
                        effective_digest,
                        check: Some(Read::start(ui, engine, move |engine, cancel| {
                            footprint(&engine, &probe, Some(cancel))
                        })),
                        result: None,
                        options: Options::default(),
                        error: None,
                    });
                }
            }
        };
        let wide = ui.available_width() >= 470.0;
        ui.horizontal_wrapped(|ui| {
            for action in [Action::Up, Action::Stop, Action::Restart, Action::Down] {
                action_button(ui, action);
            }
            if wide {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    action_button(ui, Action::Pull);
                    action_button(ui, Action::Build);
                });
            } else {
                action_button(ui, Action::Build);
                action_button(ui, Action::Pull);
            }
        });
    }

    pub fn tick(&mut self, target: &JobTarget) -> bool {
        let Some(projects) = self.records.get_mut(target) else { return false };
        let mut changed = false;
        for record in projects.values_mut().filter(|record| record.pending) {
            if !matches!(record.job.snapshot().state, JobState::Queued | JobState::Running) {
                record.pending = false;
                changed = true;
            }
        }
        changed
    }

    pub fn show_status(&self, ui: &mut Ui, engine: &Engine, project: &Project) {
        if let Some(record) = self.records.get(&engine.job_target()).and_then(|jobs| jobs.get(project)) {
            let job = record.job.snapshot();
            let state = match job.state {
                JobState::Queued => "Queued",
                JobState::Running => "Running",
                JobState::Succeeded => "Succeeded",
                JobState::Failed => "Failed",
                JobState::Canceled => "Canceled",
                JobState::Unknown => {
                    "Outcome unknown. Refresh and check the project before retrying."
                }
            };
            ui.label(format!("{} · {state}", job.operation));
            if job.state == JobState::Failed {
                ui.colored_label(page::theme(ui).danger, if job.output.is_empty() {
                    "Compose reported an error. Validate the config and check engine and registry access."
                } else {
                    &job.output
                });
            }
            if matches!(job.state, JobState::Queued | JobState::Running)
                && ui.button("Cancel action").clicked()
            {
                record.job.cancel();
            }
        }
    }
}

fn enqueue(engine: &Engine, queue: &mut JobQueue, confirm: &Confirm) -> Result<Job, String> {
    let Some(Ok(reviewed)) = &confirm.result else {
        return Err("Review project identity before proceeding.".into());
    };
    let reviewed = reviewed.clone();
    let command = compose_command(
        engine,
        docker(engine, &confirm.project, confirm.action, &confirm.options),
    );
    let target = engine.clone();
    let project = confirm.project.clone();
    let action = confirm.action;
    let remove_volumes = confirm.options.volumes;
    let effective_digest = confirm.effective_digest;
    let check = Box::new(move || {
        let current = footprint(&target, &project, None)?;
        if current != reviewed {
            return Err(
                "The project’s resources changed. Refresh and review the action again.".into(),
            );
        }
        match action {
            Action::Down => verify_managed_assets(&target, &project, &current, remove_volumes)?,
            Action::Up => verify_managed_assets(&target, &project, &current, true)?,
            _ => {}
        }
        if effective_config_digest(&target, &project)? != effective_digest {
            return Err(
                "The effective Compose config changed. Review it again before running this action."
                    .into(),
            );
        }
        Ok(())
    });
    queue
        .submit_compose(
            engine,
            command,
            &format!("Compose {}", action.label()),
            &confirm.project,
            Duration::from_secs(
                if matches!(action, Action::Build | Action::Pull | Action::Up) {
                    1200
                } else {
                    180
                },
            ),
            check,
        )
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::preflight::{same_project, valid_resource_name};
    use super::*;

    fn project() -> (Engine, Project) {
        (
            Engine::Local(crate::docker::EngineTarget::new("default").unwrap()),
            Project {
                name: "fixture".into(),
                directory: "/srv/fixture".into(),
                files: vec![
                    "/srv/fixture/compose.yml".into(),
                    "/srv/fixture/override.yml".into(),
                ],
            },
        )
    }

    #[test]
    fn compose_completion_is_consumed_once_on_the_correct_engine() {
        let (engine, project) = project();
        let mut queue = JobQueue::default();
        queue.record_engine_restart("fixture".into(), std::time::SystemTime::now(), Ok("done"));
        let job = queue.records().back().unwrap().clone();
        let target = job.snapshot().target;
        let mut actions = Actions::default();
        actions.records.entry(target.clone()).or_default()
            .insert(project, Record { job, pending: true });
        assert!(!actions.tick(&engine.job_target()));
        assert!(actions.tick(&target));
        assert!(!actions.tick(&target));
    }

    #[test]
    fn down_preserves_data_without_explicit_options() {
        let (engine, project) = project();
        let command = docker(&engine, &project, Action::Down, &Options::default());
        assert!(command.argv().ends_with(&[
            "down".into(),
            "--volumes=false".into(),
            "--remove-orphans=false".into()
        ]));
        let options = Options {
            volumes: true,
            orphans: true,
            reuse: false,
        };
        let command = docker(&engine, &project, Action::Down, &options);
        assert!(command.argv().ends_with(&[
            "down".into(),
            "--volumes=true".into(),
            "--remove-orphans=true".into()
        ]));
    }

    #[test]
    fn closing_confirmation_discards_its_pending_resource_check() {
        let (_, project) = project();
        let (send, check) = std::sync::mpsc::channel();
        let mut actions = Actions {
            confirm: Some(Confirm {
                action: Action::Down,
                project,
                effective_digest: [0; 32],
                check: Some(Read::from_receiver(check)),
                result: None,
                options: Options::default(),
                error: None,
            }),
            ..Default::default()
        };
        actions.close();
        assert!(actions.confirm.is_none());
        assert!(send.send(Err("fixture".into())).is_err());
    }

    #[test]
    fn down_requires_concrete_resource_names() {
        assert!(valid_resource_name("fixture_data"));
        assert!(!valid_resource_name("${VOLUME_NAME}"));
    }

    #[test]
    fn compose_name_match_alone_does_not_allow_mutation() {
        let (engine, project) = project();
        assert!(same_project(
            &engine,
            &project,
            "/srv/fixture/",
            "/srv/fixture/compose.yml,/srv/fixture/override.yml"
        ));
        assert!(!same_project(
            &engine,
            &project,
            "/srv/other",
            "/srv/fixture/compose.yml,/srv/fixture/override.yml"
        ));
        assert!(!same_project(
            &engine,
            &project,
            "/srv/fixture",
            "/srv/fixture/override.yml,/srv/fixture/compose.yml"
        ));
        assert!(!same_project(&engine, &project, "/srv/fixture", ""));
    }
}
