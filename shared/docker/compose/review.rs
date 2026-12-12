//! Read the Compose model and project status, then project only safe fields for the UI.

use super::{compose_query, config_model::ConfigModel, rows, transport::capture_with_cancel, valid_name, Project};
use crate::docker::{image_actions::valid_reference, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, net::IpAddr, sync::atomic::AtomicBool};

pub(in crate::docker) fn effective_config_digest(engine: &Engine, project: &Project) -> Result<[u8; 32], String> {
    config_digest(engine, project, None)
}

fn config_digest(engine: &Engine, project: &Project, cancel: Option<&AtomicBool>) -> Result<[u8; 32], String> {
    use sha2::{Digest, Sha256};
    let resolved = capture_with_cancel(
        compose_query(engine, project.docker(engine, "config").args(["--format", "json"])),
        "Could not verify the effective Compose config. Validate it and review again.",
        cancel,
    )?;
    Ok(Sha256::digest(resolved.as_bytes()).into())
}

pub(super) fn review(engine: Engine, project: &Project, cancel: &AtomicBool) -> Result<Review, String> {
    project.validate(&engine)?;
    // Bind the redacted display to one stable effective config without retaining its contents.
    let cancel = Some(cancel);
    let digest_before = config_digest(&engine, project, cancel).ok();
    let options = ["--no-interpolate", "--no-env-resolution"];
    let output = capture_with_cancel(
        compose_query(&engine, project.docker(&engine, "config").args(["--format", "json"]).args(options)),
        "Compose could not review this project. Check the file paths and Compose syntax. Raw diagnostics can include secrets.",
        cancel,
    );
    let output = match output {
        Ok(output) => output,
        Err(error) => {
            let help = capture_with_cancel(
                compose_query(&engine, project.docker(&engine, "config").arg("--help")),
                "Could not check Compose config support.",
                cancel,
            );
            if help.is_ok_and(|help| options.iter().any(|flag| !help.contains(flag))) {
                return Err("Update Docker Compose to a version that supports review without interpolation and env-file resolution.".into());
            }
            return Err(error);
        }
    };
    let model = ConfigModel::parse(&output, "Compose returned an unreadable config.")?;
    drop(output);
    let mut review = Review::from_model(&model.0);
    drop(model);
    if let Some(digest) = digest_before {
        if config_digest(&engine, project, cancel)? != digest {
            return Err("The effective Compose config changed during review. Review it again.".into());
        }
        review.effective_digest = Some(digest);
    }
    if review.summary[1].is_none() {
        // Compose assigns image names to build-only services.
        let images = capture_with_cancel(
            compose_query(&engine, project.docker(&engine, "config").args(options).arg("--images")),
            "Compose image summary unavailable.",
            cancel,
        );
        review.summary[1] = images.ok().and_then(|output| {
            let images = output.lines().map(str::trim).filter(|image| !image.is_empty())
                .collect::<std::collections::BTreeSet<_>>();
            images.iter().all(|image| valid_reference(image)).then_some(images.len())
        });
    }
    match verified_service_status(&engine, project, cancel) {
        Ok(status) => review.set_service_status(&status),
        Err(error) => review.status_error = Some(error),
    }
    Ok(review)
}

fn verified_service_status(
    engine: &Engine,
    project: &Project,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<ServiceStatus>, String> {
    let output = capture_with_cancel(
        compose_query(
            engine,
            project
                .docker(engine, "ps")
                .args(["--all", "--no-trunc", "--format", "json"]),
        ),
        "Compose service status is unavailable.",
        cancel,
    )?;
    let status = rows::<ServiceStatus>(&output)
        .map_err(|_| "Compose returned unreadable service status.".to_owned())?;
    verify_status_ids(
        &status,
        super::super::compose_actions::verified_container_ids(engine, project, cancel)?,
    )?;
    Ok(status)
}

pub(super) fn verify_status_ids(
    status: &[ServiceStatus],
    mut verified_ids: std::collections::HashSet<String>,
) -> Result<(), String> {
    if !status.iter().all(|row| verified_ids.remove(&row.id)) || !verified_ids.is_empty() {
        return Err("Compose containers changed during review. Refresh to verify service status.".into());
    }
    Ok(())
}

pub(in crate::docker) fn observed_project_status(
    engine: &Engine,
    project: &Project,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let status = verified_service_status(engine, project, Some(cancel))?;
    let running = status.iter().filter(|row| row.state == "running").count();
    Ok(format!(
        "Current project inventory: {running} running of {} containers.",
        status.len()
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct ServiceStatus {
    #[serde(rename = "ID")]
    pub(super) id: String,
    pub(super) service: String,
    pub(super) state: String,
}

pub(super) struct Service {
    pub(super) name: String,
    pub(super) source: String,
    pub(super) ports: Vec<Port>,
    pub(super) status: Option<(usize, usize)>,
}

pub(super) struct Port {
    pub(super) label: String,
    pub(super) public: Option<bool>,
}

pub(super) struct Review {
    pub(super) services: Vec<Service>,
    pub(super) config: String,
    pub(super) summary: [Option<usize>; 4],
    pub(super) status_error: Option<String>,
    pub(super) effective_digest: Option<[u8; 32]>,
}

impl Review {
    pub(super) fn container_counts(&self) -> Option<(usize, usize)> {
        self.services
            .iter()
            .try_fold((0, 0), |(running, total), service| {
                let (service_running, service_total) = service.status?;
                Some((running + service_running, total + service_total))
            })
    }

    pub(super) fn set_service_status(&mut self, status: &[ServiceStatus]) {
        for service in &mut self.services {
            let count = status
                .iter()
                .filter(|row| row.service == service.name)
                .count();
            let running = status
                .iter()
                .filter(|row| row.service == service.name && row.state == "running")
                .count();
            service.status = Some((running, count));
        }
    }

    pub(super) fn from_model(model: &Value) -> Self {
        let mut services = Vec::new();
        let mut projection = BTreeMap::new();
        let mut images = std::collections::BTreeSet::new();
        let mut has_unnamed_build = false;
        for (name, value) in model["services"].as_object().into_iter().flatten() {
            if !valid_name(name, true) {
                continue;
            }
            let image = value["image"]
                .as_str()
                .filter(|image| valid_reference(image));
            let build = !value["build"].is_null();
            if let Some(image) = image {
                images.insert(image);
            } else if build {
                has_unnamed_build = true;
            }
            let ports = value["ports"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|value| {
                    port(value).unwrap_or_else(|| Port {
                        label: "Unresolved port mapping".into(),
                        public: None,
                    })
                })
                .collect::<Vec<_>>();
            let mut safe = json!({
                "image": image,
                "build": build,
                "ports": ports.iter().map(|port| &port.label).collect::<Vec<_>>(),
            });
            for sensitive in [
                "environment",
                "env_file",
                "secrets",
                "configs",
                "labels",
                "command",
                "entrypoint",
            ] {
                if value.get(sensitive).is_some() {
                    safe[sensitive] = json!("[redacted]");
                }
            }
            projection.insert(name, safe);
            services.push(Service {
                name: name.clone(),
                source: image.map(str::to_owned).unwrap_or_else(|| {
                    if build {
                        "Build from project".into()
                    } else {
                        "Unavailable".into()
                    }
                }),
                ports,
                status: None,
            });
        }
        let names = |field: &str| {
            model[field]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(name, _)| name)
                .filter(|name| valid_name(name, true))
                .collect::<Vec<_>>()
        };
        let networks = names("networks");
        let volumes = names("volumes");
        let summary = [
            Some(services.len()),
            (!has_unnamed_build).then_some(images.len()),
            Some(volumes.len()),
            Some(networks.len()),
        ];
        let config = serde_json::to_string_pretty(&json!({
            "services": projection,
            "networks": networks,
            "volumes": volumes,
        }))
        .unwrap_or_default();
        Self {
            services,
            config,
            summary,
            status_error: None,
            effective_digest: None,
        }
    }
}

pub(super) fn port(value: &Value) -> Option<Port> {
    let target = value["target"]
        .as_u64()
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port > 0)?;
    let published = match value.get("published") {
        None => None,
        Some(Value::String(port)) => {
            if let Some((start, end)) = port.split_once('-') {
                let start = start.parse::<u16>().ok()?;
                let end = end.parse::<u16>().ok()?;
                if start == 0 || start > end {
                    return None;
                }
                Some(format!("{start}-{end}"))
            } else {
                let port = port.parse::<u16>().ok()?;
                (port != 0).then(|| port.to_string())
            }
        }
        Some(port) => {
            let port = u16::try_from(port.as_u64()?).ok()?;
            (port != 0).then(|| port.to_string())
        }
    };
    let host = value["host_ip"].as_str().filter(|host| !host.is_empty());
    let ip = host.map(str::parse::<IpAddr>).transpose().ok()?;
    let protocol = match value["protocol"].as_str().unwrap_or("tcp") {
        protocol @ ("tcp" | "udp" | "sctp") => protocol,
        _ => return None,
    };
    let address = match ip {
        Some(IpAddr::V6(ip)) => format!("[{ip}]"),
        Some(IpAddr::V4(ip)) => ip.to_string(),
        None => "0.0.0.0".into(),
    };
    let label = if let Some(host_port) = published {
        format!("{address}:{host_port} → {target}/{protocol}")
    } else {
        format!("Dynamic host port on {address} → {target}/{protocol}")
    };
    Some(Port {
        label,
        public: Some(ip.is_none_or(|ip| !ip.is_loopback())),
    })
}
