//! Recheck project identity, resource ownership, and logs against the selected engine.

use super::*;
use crate::docker::{inventory::{inspection_script, remote_batch, split_snapshot, LIST_SEPARATOR}, DockerCommand};
use crate::docker::compose::{compose_query, config_model::ConfigModel};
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

fn same_path(engine: &Engine, left: &str, right: &str) -> bool {
    fn trim(path: &str) -> &str {
        if path == "/" { path } else { path.trim_end_matches('/') }
    }
    if cfg!(windows) && matches!(engine, Engine::Local(_)) {
        trim(&left.replace('\\', "/")).eq_ignore_ascii_case(trim(&right.replace('\\', "/")))
    } else {
        trim(left) == trim(right)
    }
}

pub(super) fn same_project(engine: &Engine, project: &Project, directory: &str, files: &str) -> bool {
    let mut actual = files.split(',');
    same_path(engine, &project.directory, directory)
        && project.files.iter().all(|file| {
            !file.contains(',') && actual.next().is_some_and(|path| same_path(engine, file, path))
        })
        && actual.next().is_none()
}

fn read_project(
    engine: &Engine, project: &Project, cancel: Option<&AtomicBool>, include_resources: bool,
) -> Result<Footprint, String> {
    project.validate(engine)?;
    if project.files.iter().any(|file| file.contains(',')) {
        return Err(
            "Compose cannot unambiguously identify a project whose file path contains a comma."
                .into(),
        );
    }
    let filter = format!("label=com.docker.compose.project={}", project.name);
    let format = r#"{"id":{{json .Id}},"name":{{json .Name}},"directory":{{json (index .Config.Labels "com.docker.compose.project.working_dir")}},"files":{{json (index .Config.Labels "com.docker.compose.project.config_files")}}}"#;
    let ps = ["--all", "--no-trunc", "--filter", &filter, "--format", "{{json .ID}}"];
    let list = ["ls", "--format", "{{json .Name}}", "--filter", &filter];
    let snapshot = remote_batch(engine, cancel, || {
        let names = |kind| DockerCommand::new(engine.target(), kind).args(list).to_posix_shell();
        let prefix = if include_resources {
            format!(r#"{} || exit 1
printf '\035\n'
{} || exit 1"#, names("volume"), names("network"))
        } else {
            String::new()
        };
        let command = DockerCommand::new(engine.target(), "ps").args(ps);
        // Unlike a display inventory, incomplete inspection must stop the action.
        inspection_script(engine, &prefix, command, format)
    }).map_err(|_| "Could not verify the project’s container and resource inventory.")?;
    let mut result = if let Some(output) = snapshot {
        parse_snapshot(&output, include_resources)?
    } else {
        let output = engine.read_with_cancel("ps", &ps, cancel)
            .map_err(|_| "Could not verify the project’s existing containers.")?;
        let ids = resource_ids(&output)?;
        let mut containers = Vec::new();
        for batch in engine.inspect_batches("container", &ids, 64, format, cancel) {
            let (requested, inspected) = batch.map_err(|_| "Could not verify the project’s existing container labels.")?;
            containers.extend(checked_project_containers(&inspected, requested)?);
        }
        let names = |kind| if include_resources {
            resource_names(engine, kind, &list, cancel)
        } else {
            Ok(Vec::new())
        };
        Footprint { containers, volumes: names("volume")?, networks: names("network")? }
    };
    for item in &result.containers {
        if !same_project(engine, project, &item.directory, &item.files) {
            return Err("Project name collision: existing containers use a different Compose directory or file list. Open that project or choose a different project name.".into());
        }
    }
    result.containers.sort_unstable();
    Ok(result)
}

fn parse_snapshot(output: &str, include_resources: bool) -> Result<Footprint, String> {
    let snapshot = split_snapshot(output)?;
    let (ids, inspected) = snapshot.attachments.ok_or("Incomplete Compose inspection.")?;
    let (volumes, networks) = if include_resources {
        snapshot.rows.split_once(LIST_SEPARATOR).ok_or("Incomplete Compose resource list.")?
    } else if snapshot.rows.is_empty() {
        ("", "")
    } else {
        return Err("Unexpected Compose inventory output.".into());
    };
    Ok(Footprint {
        containers: checked_project_containers(inspected, &resource_ids(ids)?)?,
        volumes: sorted_names(volumes, "volume")?,
        networks: sorted_names(networks, "network")?,
    })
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
    Ok(read_project(engine, project, cancel, false)?.containers
        .into_iter()
        .map(|row| row.id)
        .collect())
}

fn resource_names(
    engine: &Engine, kind: &str, args: &[&str], cancel: Option<&AtomicBool>,
) -> Result<Vec<String>, String> {
    let output = engine
        .read_with_cancel(kind, args, cancel)
        .map_err(|_| format!("Could not verify the project’s existing {kind} resources."))?;
    sorted_names(&output, kind)
}

fn sorted_names(output: &str, kind: &str) -> Result<Vec<String>, String> {
    let mut names = crate::docker::parsers::resource_names(output, kind)
        .collect::<Result<Vec<_>, _>>()?;
    names.sort_unstable();
    Ok(names)
}

pub(super) fn footprint(engine: &Engine, project: &Project, cancel: Option<&AtomicBool>) -> Result<Footprint, String> {
    read_project(engine, project, cancel, true)
}

pub(super) fn verify_managed_assets(
    engine: &Engine,
    project: &Project,
    seen: &Footprint,
    check_volumes: bool,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let command = project.docker(engine, "config").args([
        "--format",
        "json",
        "--no-interpolate",
        "--no-env-resolution",
    ]);
    let bytes = capture_with_cancel(
        compose_query(engine, command),
        "Could not verify the project’s named resource scope.",
        Some(cancel),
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
        let existing = resource_names(engine, kind, &["ls", "--format", "{{json .Name}}"], Some(cancel))?;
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
    cancel: &AtomicBool,
) -> Result<Command, String> {
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        return Err("Log request canceled.".into());
    }
    if read_project(engine, project, Some(cancel), false)?.containers.is_empty() {
        return Err("This Compose project has no containers with logs yet.".into());
    }
    let mut docker =
        project
            .docker(engine, "logs")
            .args(["--no-color", "--tail", "200", "--timestamps"]);
    if follow {
        docker = docker.arg("--follow");
    }
    Ok(compose_query(engine, docker))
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

#[cfg(test)]
#[test]
fn compose_snapshot_requires_every_requested_section_and_container() {
    let rows = "\"z\"\n\"a\"\n\x1d\n\"edge\"\n\x1e\n";
    let output = format!("{rows}\n\x1e\n");
    let scope = parse_snapshot(&output, true).unwrap();
    assert_eq!(scope.volumes, ["a", "z"]);
    assert_eq!(scope.networks, ["edge"]);
    assert!(parse_snapshot(&output, false).is_err());
    assert!(parse_snapshot("\x1e\n\n\x1e\n", false).is_ok());
    assert!(parse_snapshot("\x1e\n\n\x1e\n", true).is_err());
    assert!(parse_snapshot(&format!("{rows}\x1efailed\n"), true).is_err());
    assert!(parse_snapshot(&format!("{rows}\"{}\"\n\x1e\n", "a".repeat(64)), true).is_err());
}
