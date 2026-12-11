//! Validate project identity and read the Compose project inventory.

use super::*;
use super::transport::capture_with_cancel;
use std::sync::atomic::AtomicBool;

impl Project {
    pub(in crate::docker) fn validate(&self, engine: &Engine) -> Result<(), String> {
        if !valid_name(&self.name, false) {
            return Err("Use a lowercase Compose project name with letters, digits, hyphens or underscores.".into());
        }
        if !absolute(engine, &self.directory)
            || self.files.is_empty()
            || self.files.iter().any(|file| !absolute(engine, file))
        {
            return Err("Enter an absolute project directory and at least one absolute Compose file path on this engine’s machine.".into());
        }
        Ok(())
    }

    pub(in crate::docker) fn docker(&self, engine: &Engine, operation: &str) -> DockerCommand {
        let mut command = DockerCommand::new(engine.target(), "compose").args([
            "--project-directory",
            &self.directory,
            "-p",
            &self.name,
        ]);
        for file in &self.files {
            command = command.args(["-f", file.as_str()]);
        }
        command.arg(operation)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ConfigFiles {
    String(String),
    Files(Vec<String>),
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Listed {
    pub(super) name: String,
    status: String,
    config_files: ConfigFiles,
}

pub(super) struct ProjectRow {
    pub(super) project: Project,
    pub(super) status: String,
    pub(super) running: bool,
}

pub(super) enum Inventory {
    Available(Vec<ProjectRow>),
    PluginUnavailable,
}

pub(super) fn list(engine: Engine, cancel: &AtomicBool) -> Result<Inventory, String> {
    let output = capture_with_cancel(
        compose_query(
            &engine,
            DockerCommand::new(engine.target(), "compose")
                .args(["ls", "--all", "--format", "json"]),
        ),
        "Could not list Compose projects on the selected engine. Verify engine access and refresh.",
        Some(cancel),
    );
    if output.is_err()
        && engine.read_with_cancel("compose", &["version"], Some(cancel)).is_err_and(|error| missing_compose(&error))
    {
        return Ok(Inventory::PluginUnavailable);
    }
    let output = output?;
    let rows: Vec<Listed> = rows(&output)?;
    let projects = rows
        .into_iter()
        .filter_map(|row| {
            let files: Vec<String> = match row.config_files {
                ConfigFiles::String(raw) => raw
                    .split(',')
                    .map(str::trim)
                    .filter(|path| !path.is_empty())
                    .map(str::to_owned)
                    .collect(),
                ConfigFiles::Files(paths) => paths,
            };
            let first = files.first()?;
            let directory = parent(&engine, first)?;
            let project = Project {
                name: row.name,
                directory,
                files,
            };
            if project.validate(&engine).is_err() {
                return None;
            }
            let running = row
                .status
                .split(',')
                .any(|status| status.trim_start().starts_with("running"));
            let status = if row
                .status
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || " (),_-".contains(ch))
            {
                row.status
            } else {
                "Unavailable".into()
            };
            Some(ProjectRow {
                project,
                status,
                running,
            })
        })
        .collect();
    Ok(Inventory::Available(projects))
}

pub(super) fn missing_compose(error: &str) -> bool {
    error.lines().any(|line| {
        let diagnostic = line.trim().trim_end_matches('.');
        matches!(diagnostic, "docker: unknown command: docker compose" | "docker: 'compose' is not a docker command")
    })
}

pub(super) fn rows<T: serde::de::DeserializeOwned>(text: &str) -> Result<Vec<T>, String> {
    if text.trim_start().starts_with('[') {
        return serde_json::from_str(text)
            .map_err(|_| "Docker Compose returned an unreadable list.".into());
    }
    parse_json_lines(text)
        .map_err(|_| "Docker Compose returned an unreadable list.".to_owned())?
        .into_iter()
        .map(|item| {
            serde_json::from_value(item)
                .map_err(|_| "Docker Compose returned an unreadable list entry.".to_owned())
        })
        .collect()
}

pub(super) fn valid_name(name: &str, service: bool) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || b"_-".contains(&byte)
                || (service && (byte.is_ascii_uppercase() || byte == b'.'))
        })
}

fn absolute(engine: &Engine, path: &str) -> bool {
    !path.chars().any(char::is_control)
        && match engine {
            Engine::Local(_) => Path::new(path).is_absolute(),
            Engine::Remote(_) => path.starts_with('/') && !path.contains('\\'),
        }
}

pub(super) fn parent(engine: &Engine, path: &str) -> Option<String> {
    match engine {
        Engine::Local(_) => Some(Path::new(path).parent()?.to_str()?.to_owned()),
        Engine::Remote(_) => Some(path.rsplit_once('/')?.0.to_owned()).map(|parent| {
            if parent.is_empty() {
                "/".into()
            } else {
                parent
            }
        }),
    }
}
