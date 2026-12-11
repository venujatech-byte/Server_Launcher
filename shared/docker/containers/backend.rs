//! Reads container records and interprets inspected ports and mounts.

use crate::docker::{parsers::json_rows, valid_container_id, Engine};
use serde::Deserialize;
use serde_json::Value;
use std::net::IpAddr;
use std::sync::atomic::AtomicBool;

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

pub(super) fn inventory(engine: Engine, cancel: &AtomicBool) -> Result<Vec<Container>, String> {
    let output = engine.read_with_cancel(
        "ps", &["--all", "--no-trunc", "--format", LIST_FORMAT], Some(cancel),
    )?;
    json_rows(&output).collect()
}

pub(super) fn inspect(engine: &Engine, id: &str) -> Result<Value, String> {
    if !valid_container_id(id) {
        return Err("Docker returned an invalid container ID.".into());
    }
    engine.inspect("container", id)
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
