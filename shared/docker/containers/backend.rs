//! Reads container records and interprets inspected ports and mounts.

use crate::docker::{parse_inspect, parse_json_lines, valid_container_id, Engine};
use serde::Deserialize;
use serde_json::Value;
use std::net::IpAddr;

#[derive(Deserialize)]
pub(super) struct Container {
    #[serde(rename = "ID")]
    pub(super) id: String,
    #[serde(rename = "Names")]
    pub(super) name: String,
    #[serde(rename = "Image")]
    pub(super) image: String,
    #[serde(rename = "State")]
    pub(super) state: String,
    #[serde(rename = "Status", default)]
    pub(super) status: String,
    #[serde(rename = "Ports", default)]
    pub(super) ports: String,
}

const LIST_FORMAT: &str = concat!(
    r#"{"ID":{{json .ID}},"Names":{{json .Names}},"Image":{{json .Image}},"#,
    r#""State":{{json .State}},"Status":{{json .Status}},"Ports":{{json .Ports}}}"#,
);

pub(super) fn inventory(engine: Engine) -> Result<Vec<Container>, String> {
    let output =
        engine.read("ps", &["--all", "--no-trunc", "--format", LIST_FORMAT])?;
    parse_json_lines(&output)?
        .into_iter()
        .map(|value| {
            serde_json::from_value(value).map_err(|error| error.to_string())
        })
        .collect()
}

pub(super) fn inspect(engine: &Engine, id: &str) -> Result<Value, String> {
    if !valid_container_id(id) {
        return Err("Docker returned an invalid container ID.".into());
    }
    parse_inspect(&engine.read("container", &["inspect", "--", id])?)?
        .into_iter()
        .next()
        .ok_or_else(|| "Container is no longer available.".into())
}

pub(super) fn public_summary(ports: &str) -> bool {
    ports.split(',').map(str::trim).any(|mapping| {
        mapping
            .split_once("->")
            .and_then(|(host, _)| host.rsplit_once(':'))
            .and_then(|(ip, _)| {
                ip.trim_start_matches('[')
                    .trim_end_matches(']')
                    .parse::<IpAddr>()
                    .ok()
            })
            .is_some_and(|ip| !ip.is_loopback())
    })
}

pub(super) fn mount_description(mount: &serde_json::Value) -> String {
    let kind = mount["Type"].as_str().unwrap_or("mount");
    let source = mount["Name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .or_else(|| mount["Source"].as_str().filter(|source| !source.is_empty()));
    let destination = mount["Destination"].as_str().unwrap_or("Unavailable");
    let access = match mount["RW"].as_bool() {
        Some(true) => "read/write",
        Some(false) => "read-only",
        None => "access unavailable",
    };
    match source {
        Some(source) => format!("{source} → {destination} · {kind}, {access}"),
        None => format!("{destination} · {kind}, {access}"),
    }
}
