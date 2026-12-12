//! Recheck project identity, resource ownership, and logs against the selected engine.

use super::*;
use crate::docker::compose::config_model::ConfigModel;
use crate::docker::parsers::{json_rows, resource_ids, verified_rows};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Container {
    id: String,
    pub(super) name: String,
    directory: String,
    files: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Footprint {
    pub(super) containers: Vec<Container>,
    pub(super) volumes: Vec<String>,
    pub(super) networks: Vec<String>,
}

impl Footprint {
    pub(super) fn needs_reuse(&self) -> bool {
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

pub(super) fn same_project(engine: &Engine, project: &Project, directory: &str, files: &str) -> bool {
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

fn containers(engine: &Engine, project: &Project, cancel: Option<&AtomicBool>) -> Result<Vec<Container>, String> {
    project.validate(engine)?;
    if project.files.iter().any(|file| file.contains(',')) {
        return Err(
            "Compose cannot unambiguously identify a project whose file path contains a comma."
                .into(),
        );
    }
    let filter = format!("label=com.docker.compose.project={}", project.name);
    let output = engine
        .read_with_cancel(
            "ps",
            &[
                "--all",
                "--no-trunc",
                "--filter",
                &filter,
                "--format",
                "{{json .ID}}",
            ],
            cancel,
        )
        .map_err(|_| "Could not verify the project’s existing containers.".to_owned())?;
    let ids = resource_ids(&output)
        .map_err(|error| format!("Could not verify the project’s container IDs. {error}"))?;
    let mut containers = Vec::new();
    for batch in ids.chunks(64) {
        let format = r#"{"id":{{json .Id}},"name":{{json .Name}},"directory":{{json (index .Config.Labels "com.docker.compose.project.working_dir")}},"files":{{json (index .Config.Labels "com.docker.compose.project.config_files")}}}"#;
        let mut args = vec!["inspect", "--format", format, "--"];
        args.extend(batch.iter().map(String::as_str));
        let inspected = engine
            .read_with_cancel("container", &args, cancel)
            .map_err(|_| "Could not verify the project’s existing container labels.".to_owned())?;
        for item in checked_project_containers(&inspected, batch)? {
            if !same_project(engine, project, &item.directory, &item.files) {
                return Err("Project name collision: existing containers use a different Compose directory or file list. Open that project or choose a different project name.".into());
            }
            containers.push(item);
        }
    }
    containers.sort_unstable();
    Ok(containers)
}

fn checked_project_containers(output: &str, requested: &[String]) -> Result<Vec<Container>, String> {
    let rows = json_rows::<Container>(output)
        .map(|row| row.map_err(|_| "An existing container lacks usable Compose identity labels.".into()));
    verified_rows(rows, requested, |row| &row.id,
        "The project’s containers changed. Refresh and review the action again.")
}

pub(in crate::docker) fn verified_container_ids(
    engine: &Engine,
    project: &Project,
    cancel: Option<&AtomicBool>,
) -> Result<std::collections::HashSet<String>, String> {
    Ok(containers(engine, project, cancel)?
        .into_iter()
        .map(|row| row.id)
        .collect())
}

fn resources(engine: &Engine, name: &str, kind: &str, cancel: Option<&AtomicBool>) -> Result<Vec<String>, String> {
    let filter = format!("label=com.docker.compose.project={name}");
    resource_names(engine, kind, Some(&filter), cancel)
}

fn resource_names(
    engine: &Engine,
    kind: &str,
    filter: Option<&str>,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<String>, String> {
    let mut args = vec!["ls", "--format", "{{json .Name}}"];
    if let Some(filter) = filter {
        args.extend(["--filter", filter]);
    }
    let output = engine
        .read_with_cancel(kind, &args, cancel)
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

pub(super) fn footprint(engine: &Engine, project: &Project, cancel: Option<&AtomicBool>) -> Result<Footprint, String> {
    Ok(Footprint {
        containers: containers(engine, project, cancel)?,
        volumes: resources(engine, &project.name, "volume", cancel)?,
        networks: resources(engine, &project.name, "network", cancel)?,
    })
}

pub(super) fn verify_managed_assets(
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
    let config = ConfigModel::parse(&bytes, "Could not read the project’s named resource scope.")?;
    drop(bytes);
    for (kind, field, owned) in [
        ("network", "networks", &seen.networks),
        ("volume", "volumes", &seen.volumes),
    ] {
        if kind == "volume" && !check_volumes {
            continue;
        }
        let mut managed = managed_definitions(&config.0[field]).peekable();
        if managed.peek().is_none() {
            continue;
        }
        let existing = resource_names(engine, kind, None, None)?;
        for (key, definition) in managed {
            let name = definition["name"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{}_{key}", project.name));
            if !valid_resource_name(&name) {
                return Err(format!(
                    "A concrete, non-interpolated {kind} name is needed to verify this action."
                ));
            }
            verify_ownership(kind, &name, &existing, owned)?;
        }
    }
    Ok(())
}

fn managed_definitions(section: &serde_json::Value) -> impl Iterator<Item = (&String, &serde_json::Value)> {
    section.as_object().into_iter().flatten()
        .filter(|(_, definition)| definition["external"].as_bool() != Some(true))
}

#[cfg(test)]
#[test]
fn external_resources_need_no_engine_inventory() {
    use serde_json::json;
    assert!(managed_definitions(&json!({})).next().is_none());
    assert!(managed_definitions(&json!({"edge":{"external":true}})).next().is_none());
    let mixed = json!({"edge":{"external":true}, "internal":{}, "data":{"external":false}});
    assert_eq!(managed_definitions(&mixed).count(), 2);
}

pub(super) fn verify_ownership(
    kind: &str,
    name: &str,
    existing: &[String],
    owned: &[String],
) -> Result<(), String> {
    // Both lists are sorted by resource_names. Only the selected name matters.
    let count = |names: &[String]| {
        names.partition_point(|n| n.as_str() <= name) - names.partition_point(|n| n.as_str() < name)
    };
    match (count(existing), count(owned)) {
        (0, 0) | (1, 1) => Ok(()),
        (1, 0) => Err(format!("This action is blocked because {kind} {name} is not owned by the selected Compose project.")),
        _ => Err(format!("The {kind} {name} changed or is ambiguous. Refresh and verify ownership before retrying.")),
    }
}

pub(super) fn valid_resource_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

pub(in crate::docker) fn logs_command(
    engine: &Engine,
    project: &Project,
    follow: bool,
) -> Result<Command, String> {
    if containers(engine, project, None)?.is_empty() {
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

#[cfg(test)]
#[test]
fn compose_preflight_rejects_duplicate_and_unrequested_container_ids() {
    let first = "a".repeat(64);
    let second = "b".repeat(64);
    let other = "c".repeat(64);
    let row = |id: &str| serde_json::json!({
        "id":id, "name":"/fixture", "directory":"/srv", "files":"/srv/compose.yaml"
    }).to_string();
    let requested = [first.clone(), second.clone()];
    let first_row = row(&first);
    assert!(checked_project_containers(&format!("{}\n{first_row}", row(&second)), &requested).is_ok());
    assert!(checked_project_containers(&format!("{first_row}\n{first_row}"), &requested).is_err());
    assert!(checked_project_containers(&format!("{first_row}\n{}", row(&other)), &requested).is_err());
}
