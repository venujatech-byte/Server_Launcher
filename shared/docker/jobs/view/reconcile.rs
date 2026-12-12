//! Observe the engine after an interrupted job without replaying the operation.

use super::*;

pub(super) fn start_check(ui: &Ui, engine: &Engine, probe: Probe, check: &mut Check, epoch: u64) {
    check.epoch = epoch;
    check.pending = Some(Read::start(ui, engine, move |engine, cancel| {
        if let Probe::Compose(project) = &probe {
            return crate::docker::compose::observed_project_status(&engine, project, cancel);
        }
        observe(&probe, |operation, args| engine.read_with_cancel(operation, args, Some(cancel)))
    }));
}

#[derive(Deserialize)]
struct Container {
    #[serde(rename = "ID")]
    id: String,
    #[serde(rename = "Names")]
    names: String,
    #[serde(rename = "State")]
    state: String,
}

fn read_containers(output: &str) -> Result<Vec<Container>, String> {
    parse_json_lines(output)
        .map_err(|_| unavailable())?
        .into_iter()
        .map(|row| serde_json::from_value(row).map_err(|_| unavailable()))
        .collect()
}

pub(super) fn unavailable() -> String {
    "The current engine state could not be verified.".into()
}

pub(super) fn observe(
    probe: &Probe,
    mut read: impl FnMut(&str, &[&str]) -> Result<String, String>,
) -> Result<String, String> {
    match probe {
        Probe::Container(value) | Probe::ContainerName(value) if !value.is_empty() => {
            let by_id = matches!(probe, Probe::Container(_));
            let filter = format!("{}={value}", if by_id { "id" } else { "name" });
            let output = read(
                "ps",
                &[
                    "--all",
                    "--no-trunc",
                    "--filter",
                    &filter,
                    "--format",
                    "{{json .}}",
                ],
            )
            .map_err(|_| unavailable())?;
            let rows = read_containers(&output)?;
            if let Some(row) = rows.iter().find(|row| {
                if by_id {
                    &row.id == value
                } else {
                    row.names
                        .split(',')
                        .any(|name| name.trim_start_matches('/') == value)
                }
            }) {
                let state = if matches!(
                    row.state.as_str(),
                    "created"
                        | "running"
                        | "paused"
                        | "restarting"
                        | "removing"
                        | "exited"
                        | "dead"
                ) {
                    row.state.as_str()
                } else {
                    "unavailable"
                };
                Ok(format!("Container state: {state}."))
            } else {
                Ok("Container is absent from the current inventory.".into())
            }
        }
        Probe::Image(reference) if !reference.is_empty() => {
            let output = read(
                "image",
                &["inspect", "--format", "{{json .Id}}", "--", reference],
            )
            .map_err(|_| {
                "The engine did not confirm a local image for this reference.".to_owned()
            })?;
            let image: String = serde_json::from_str(&output).map_err(|_| unavailable())?;
            crate::docker::images::validate_id(&image).map_err(|_| unavailable())?;
            Ok(format!("Local image currently resolves to {image}."))
        }
        Probe::Volume(name) if !name.is_empty() => {
            let filter = format!("name={name}");
            let output = read(
                "volume",
                &["ls", "--filter", &filter, "--format", "{{json .Name}}"],
            )
            .map_err(|_| unavailable())?;
            let names = read_strings(&output)?;
            Ok(if names.iter().any(|item| item == name) {
                "Volume is present."
            } else {
                "Volume is absent."
            }
            .into())
        }
        Probe::Network(value) | Probe::NetworkName(value) if !value.is_empty() => {
            let by_id = matches!(probe, Probe::Network(_));
            let filter = format!("{}={value}", if by_id { "id" } else { "name" });
            let format = if by_id {
                "{{json .ID}}"
            } else {
                "{{json .Name}}"
            };
            let output = read(
                "network",
                &["ls", "--no-trunc", "--filter", &filter, "--format", format],
            )
            .map_err(|_| unavailable())?;
            let names = read_strings(&output)?;
            Ok(if names.iter().any(|item| item == value) {
                "Network is present."
            } else {
                "Network is absent."
            }
            .into())
        }
        Probe::NetworkAttachment { network, container } => {
            let output = read(
                "container",
                &[
                    "inspect",
                    "--format",
                    "{{json .NetworkSettings.Networks}}",
                    "--",
                    container,
                ],
            )
            .map_err(|_| unavailable())?;
            let networks: std::collections::HashMap<String, serde_json::Value> =
                serde_json::from_str(&output).map_err(|_| unavailable())?;
            let attached = networks
                .values()
                .any(|item| item["NetworkID"].as_str() == Some(network));
            Ok(if attached {
                "Container is currently configured on this network."
            } else {
                "Container has no confirmed attachment to this network."
            }
            .into())
        }
        _ => {
            let output = read("info", &["--format", "{{json .ServerVersion}}"])
                .map_err(|_| unavailable())?;
            let version: String = serde_json::from_str(&output).map_err(|_| unavailable())?;
            if version.trim().is_empty() {
                return Err(unavailable());
            }
            Ok("Engine is reachable. This operation has no read-only outcome check.".into())
        }
    }
}

fn read_strings(output: &str) -> Result<Vec<String>, String> {
    parse_json_lines(output)
        .map_err(|_| unavailable())?
        .into_iter()
        .map(|row| row.as_str().map(str::to_owned).ok_or_else(unavailable))
        .collect()
}
