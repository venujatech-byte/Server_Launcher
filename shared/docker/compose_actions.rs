use super::{
    compose::{capture, compose_command, effective_config_digest, Project},
    containers::{poll, spawn},
    jobs::{Job, JobQueue, JobState},
    page, parse_json_lines, Engine,
};
use egui::{RichText, Ui};
use serde::Deserialize;
use std::{process::Command, sync::mpsc::Receiver, time::Duration};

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
) -> super::DockerCommand {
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

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
struct Container {
    id: String,
    name: String,
    directory: String,
    files: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Footprint {
    containers: Vec<Container>,
    volumes: Vec<String>,
    networks: Vec<String>,
}

impl Footprint {
    fn needs_reuse(&self) -> bool {
        self.containers.is_empty() && (!self.volumes.is_empty() || !self.networks.is_empty())
    }
}

fn normalized(engine: &Engine, value: &str) -> String {
    let windows = cfg!(windows) && matches!(engine, Engine::Local(_));
    let path = if windows {
        value.replace('\\', "/").to_ascii_lowercase()
    } else {
        value.to_owned()
    };
    if path == "/" {
        path
    } else {
        path.trim_end_matches('/').into()
    }
}

fn same_project(engine: &Engine, project: &Project, directory: &str, files: &str) -> bool {
    if project.files.iter().any(|file| file.contains(',')) {
        return false;
    }
    let expected = project
        .files
        .iter()
        .map(|file| normalized(engine, file))
        .collect::<Vec<_>>();
    let actual = files
        .split(',')
        .map(|file| normalized(engine, file))
        .collect::<Vec<_>>();
    normalized(engine, &project.directory) == normalized(engine, directory) && expected == actual
}

fn containers(engine: &Engine, project: &Project) -> Result<Vec<Container>, String> {
    project.validate(engine)?;
    if project.files.iter().any(|file| file.contains(',')) {
        return Err(
            "Compose cannot unambiguously identify a project whose file path contains a comma."
                .into(),
        );
    }
    let filter = format!("label=com.docker.compose.project={}", project.name);
    let output = engine
        .read(
            "ps",
            &[
                "--all",
                "--no-trunc",
                "--filter",
                &filter,
                "--format",
                "{{json .ID}}",
            ],
        )
        .map_err(|_| "Could not verify the project’s existing containers.".to_owned())?;
    let ids = parse_json_lines(&output)
        .map_err(|_| "Docker returned an unreadable project container list.".to_owned())?;
    let mut containers = Vec::new();
    for batch in ids.chunks(64) {
        let format = r#"{"id":{{json .Id}},"name":{{json .Name}},"directory":{{json (index .Config.Labels "com.docker.compose.project.working_dir")}},"files":{{json (index .Config.Labels "com.docker.compose.project.config_files")}}}"#;
        let mut args = vec!["inspect", "--format", format, "--"];
        for id in batch {
            args.push(
                id.as_str()
                    .filter(|id| super::valid_container_id(id))
                    .ok_or("Docker returned an invalid container ID.")?,
            );
        }
        let inspected = engine
            .read("container", &args)
            .map_err(|_| "Could not verify the project’s existing container labels.".to_owned())?;
        let rows = parse_json_lines(&inspected)
            .map_err(|_| "Docker returned unreadable project container labels.".to_owned())?;
        if rows.len() != batch.len() {
            return Err(
                "The project’s containers changed. Refresh and review the action again.".into(),
            );
        }
        for row in rows {
            let item: Container = serde_json::from_value(row).map_err(|_| {
                "An existing container lacks usable Compose identity labels.".to_owned()
            })?;
            if !super::valid_container_id(&item.id)
                || !same_project(engine, project, &item.directory, &item.files)
            {
                return Err("Project name collision: existing containers use a different Compose directory or file list. Open that project or choose a different project name.".into());
            }
            containers.push(item);
        }
    }
    containers.sort_unstable();
    Ok(containers)
}

pub(super) fn verified_container_ids(
    engine: &Engine,
    project: &Project,
) -> Result<std::collections::HashSet<String>, String> {
    Ok(containers(engine, project)?
        .into_iter()
        .map(|row| row.id)
        .collect())
}

fn resources(engine: &Engine, name: &str, kind: &str) -> Result<Vec<String>, String> {
    let filter = format!("label=com.docker.compose.project={name}");
    resource_names(engine, kind, Some(&filter))
}

fn resource_names(
    engine: &Engine,
    kind: &str,
    filter: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut args = vec!["ls", "--format", "{{json .Name}}"];
    if let Some(filter) = filter {
        args.extend(["--filter", filter]);
    }
    let output = engine
        .read(kind, &args)
        .map_err(|_| format!("Could not verify the project’s existing {kind} resources."))?;
    let mut names = parse_json_lines(&output)
        .map_err(|_| format!("Docker returned an unreadable {kind} list."))?
        .into_iter()
        .map(|value| {
            value
                .as_str()
                .filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
                .map(str::to_owned)
                .ok_or_else(|| format!("Docker returned an invalid {kind} name."))
        })
        .collect::<Result<Vec<_>, _>>()?;
    names.sort_unstable();
    Ok(names)
}

fn footprint(engine: &Engine, project: &Project) -> Result<Footprint, String> {
    Ok(Footprint {
        containers: containers(engine, project)?,
        volumes: resources(engine, &project.name, "volume")?,
        networks: resources(engine, &project.name, "network")?,
    })
}

fn verify_managed_assets(
    engine: &Engine,
    project: &Project,
    seen: &Footprint,
    check_volumes: bool,
) -> Result<(), String> {
    let command = project.docker(engine, "config").args([
        "--format",
        "json",
        "--no-interpolate",
        "--no-env-resolution",
    ]);
    let bytes = capture(
        compose_command(engine, command),
        "Could not verify the project’s named resource scope.",
    )?;
    let config: serde_json::Value = serde_json::from_str(&bytes)
        .map_err(|_| "Could not read the project’s named resource scope.".to_owned())?;
    for (kind, field, owned) in [
        ("network", "networks", &seen.networks),
        ("volume", "volumes", &seen.volumes),
    ] {
        if kind == "volume" && !check_volumes {
            continue;
        }
        let Some(definitions) = config[field].as_object() else {
            continue;
        };
        let existing = resource_names(engine, kind, None)?;
        for (key, definition) in definitions {
            if definition["external"].as_bool() == Some(true) {
                continue;
            }
            let name = definition["name"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{}_{key}", project.name));
            if !valid_resource_name(&name) {
                return Err(format!(
                    "A concrete, non-interpolated {kind} name is needed to verify this action."
                ));
            }
            let all_count = existing.iter().filter(|item| **item == name).count();
            let owned_count = owned.iter().filter(|item| **item == name).count();
            if all_count > owned_count {
                return Err(format!("This action is blocked because {kind} {name} is not owned by the selected Compose project."));
            }
        }
    }
    Ok(())
}

fn valid_resource_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

pub(super) fn logs_command(
    engine: &Engine,
    project: &Project,
    follow: bool,
) -> Result<Command, String> {
    if containers(engine, project)?.is_empty() {
        return Err("This Compose project has no containers with logs yet.".into());
    }
    let mut docker =
        project
            .docker(engine, "logs")
            .args(["--no-color", "--tail", "200", "--timestamps"]);
    if follow {
        docker = docker.arg("--follow");
    }
    Ok(compose_command(engine, docker))
}

struct Confirm {
    action: Action,
    project: Project,
    effective_digest: [u8; 32],
    check: Option<Receiver<Result<Footprint, String>>>,
    result: Option<Result<Footprint, String>>,
    options: Options,
    error: Option<String>,
}

struct Record {
    project: Project,
    job: Job,
    prior: JobState,
}

#[derive(Default)]
pub(super) struct Actions {
    confirm: Option<Confirm>,
    records: Vec<Record>,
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
        let in_flight = self.records.iter().any(|record| {
            let job = record.job.snapshot();
            job.target == engine.job_target()
                && matches!(job.state, JobState::Queued | JobState::Running)
        });
        let reason = if stale {
            Some("Wait for the engine connection before changing the project.")
        } else if in_flight {
            Some("Wait for the Compose job on this engine to finish.")
        } else if reviewed.is_none() {
            Some("Validate and review the Compose config before making changes.")
        } else {
            None
        };
        ui.horizontal_wrapped(|ui| {
            for action in [
                Action::Build,
                Action::Pull,
                Action::Up,
                Action::Stop,
                Action::Restart,
                Action::Down,
            ] {
                let mut button = egui::Button::new(action.label());
                if matches!(action, Action::Stop | Action::Down) {
                    button = button.fill(page::theme(ui).danger_subtle);
                }
                if ui
                    .add_enabled(reason.is_none(), button)
                    .on_disabled_hover_text(reason.unwrap_or_default())
                    .clicked()
                {
                    let Some(effective_digest) = reviewed else { continue };
                    let probe = project.clone();
                    self.confirm = Some(Confirm {
                        action,
                        project: project.clone(),
                        effective_digest,
                        check: Some(spawn(ui, engine, move |engine| footprint(&engine, &probe))),
                        result: None,
                        options: Options::default(),
                        error: None,
                    });
                }
            }
        });
    }

    pub fn tick(&mut self, ctx: &egui::Context, engine: &Engine) -> bool {
        let target = engine.job_target();
        let mut changed = false;
        for record in &mut self.records {
            let job = record.job.snapshot();
            if job.target != target {
                continue;
            }
            if matches!(job.state, JobState::Queued | JobState::Running) {
                ctx.request_repaint_after(Duration::from_millis(250));
            } else if job.state != record.prior {
                changed = true;
            }
            record.prior = job.state;
        }
        changed
    }

    pub fn show_status(&self, ui: &mut Ui, engine: &Engine, project: &Project) {
        let target = engine.job_target();
        if let Some(record) = self
            .records
            .iter()
            .rev()
            .find(|record| record.project == *project && record.job.snapshot().target == target)
        {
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

    pub fn show_confirm(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        stale: bool,
    ) {
        let Some(confirm) = &mut self.confirm else {
            return;
        };
        if let Some(result) = poll(&mut confirm.check) {
            confirm.result = Some(result);
        }
        let mut dismiss = false;
        let mut queued = None;
        egui::Window::new(format!("{} Compose Project", confirm.action.label()))
            .id(egui::Id::new("compose-action-confirm")).collapsible(false).default_width(400.0)
            .show(ui.ctx(), |ui| {
                super::page::match_widgets(ui);
                ui.label(RichText::new(&confirm.project.name).strong());
                ui.label(engine_name);
                ui.label(&confirm.project.directory);
                for file in &confirm.project.files { ui.label(file); }
                let allowed = match &confirm.result {
                    Some(Ok(resources)) => {
                        list_resource(ui, "Containers", resources.containers.iter().map(|row| row.name.trim_start_matches('/')));
                        if confirm.action == Action::Down || resources.needs_reuse() {
                            list_resource(ui, "Named volumes", resources.volumes.iter().map(String::as_str));
                            list_resource(ui, "Networks", resources.networks.iter().map(String::as_str));
                        }
                        if confirm.action == Action::Down && !resources.containers.is_empty() {
                            ui.colored_label(page::theme(ui).warning, "Down removes the selected project’s service containers and its Compose networks.");
                            ui.checkbox(&mut confirm.options.volumes, "Also remove volumes");
                            if confirm.options.volumes {
                                ui.colored_label(page::theme(ui).danger, "Deletes named volumes declared in these files and anonymous volumes attached to this project’s containers.");
                            } else {
                                ui.label("Volumes will be kept.");
                            }
                            ui.checkbox(&mut confirm.options.orphans, "Also remove orphan containers");
                            if confirm.options.orphans {
                                ui.colored_label(page::theme(ui).warning, "Removes containers whose services are absent from these files.");
                            } else {
                                ui.label("Orphan containers will be kept.");
                            }
                        }
                        if confirm.action == Action::Up && resources.needs_reuse() {
                            ui.colored_label(page::theme(ui).warning, "This name already has labeled resources without containers. Their original Compose files cannot be verified.");
                            ui.checkbox(&mut confirm.options.reuse, "Reuse these volumes and networks");
                        }
                        if confirm.action.needs_containers() && resources.containers.is_empty() {
                            ui.label("No verified containers belong to this project.");
                            false
                        } else {
                            confirm.action != Action::Up || !resources.needs_reuse() || confirm.options.reuse
                        }
                    }
                    Some(Err(error)) => {
                        ui.colored_label(page::theme(ui).danger, error);
                        false
                    }
                    None => {
                        ui.spinner();
                        ui.label("Checking project identity…");
                        false
                    }
                };
                if let Some(error) = &confirm.error { ui.colored_label(page::theme(ui).danger, error); }
                if stale { ui.colored_label(page::theme(ui).warning, "Wait for the engine connection."); }
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() { dismiss = true; }
                    if ui.add_enabled(allowed && !stale, egui::Button::new(confirm.action.label()))
                        .on_disabled_hover_text("Confirm the project identity and wait for the engine connection.").clicked() {
                        match enqueue(engine, queue, confirm) {
                            Ok(job) => { queued = Some(job); dismiss = true; }
                            Err(error) => confirm.error = Some(error),
                        }
                    }
                });
            });
        if let Some(job) = queued {
            self.records.push(Record {
                project: confirm.project.clone(),
                job,
                prior: JobState::Queued,
            });
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        if dismiss {
            self.close();
        }
    }
}

fn list_resource<'a>(ui: &mut Ui, label: &str, names: impl Iterator<Item = &'a str>) {
    let names = names.collect::<Vec<_>>();
    if !names.is_empty() {
        ui.label(format!("{label}: {}", names.join(", ")));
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
        let current = footprint(&target, &project)?;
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
            return Err("The effective Compose config changed. Review it again before running this action.".into());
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
    use super::*;

    fn project() -> (Engine, Project) {
        (
            Engine::Local(super::super::EngineTarget::new("default").unwrap()),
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
