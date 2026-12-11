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

impl Container {
    pub(super) fn is_stopped(&self) -> bool {
        matches!(self.state.as_str(), "exited" | "dead" | "created")
    }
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

pub(super) fn inspect(engine: &Engine, id: &str, cancel: &AtomicBool) -> Result<Value, String> {
    if !valid_container_id(id) {
        return Err("Docker returned an invalid container ID.".into());
    }
    engine.inspect_with_cancel("container", id, Some(cancel))
}

pub(super) fn public_summary(ports: &str) -> bool {
    published_hosts(ports).any(|ip| ip.is_some_and(|ip| !ip.is_loopback()))
}

pub(super) fn port_scope(ports: &str, public: bool) -> Option<&'static str> {
    if public {
        Some("Public binding")
    } else if ports.contains("->") {
        published_hosts(ports)
            .all(|ip| ip.is_some_and(|ip| ip.is_loopback()))
            .then_some("Loopback only")
    } else {
        (!ports.is_empty()).then_some("Not published")
    }
}

fn published_hosts(ports: &str) -> impl Iterator<Item = Option<IpAddr>> + '_ {
    ports.split(',').filter_map(|mapping| {
        let (host, _) = mapping.split_once("->")?;
        Some(host.trim().rsplit_once(':').and_then(|(ip, _)| {
            ip.trim_start_matches('[').trim_end_matches(']').parse().ok()
        }))
    })
}

#[cfg(test)]
#[test]
fn port_scope_labels_only_verified_addresses() {
    for (ports, expected) in [
        ("127.0.0.1:3000->3000/tcp, [::1]:3001->3001/tcp", Some("Loopback only")),
        ("127.0.0.1:3000->3000/tcp, 0.0.0.0:4000->4000/tcp", Some("Public binding")),
        ("unknown:3000->3000/tcp", None),
        ("3000/tcp", Some("Not published")),
        ("", None),
    ] {
        assert_eq!(port_scope(ports, public_summary(ports)), expected);
    }
}

pub(super) fn mount_details(mount: &serde_json::Value) -> (String, &str, &str) {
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
    let path = match source {
        Some(source) => format!("{source} → {destination}"),
        None => destination.to_owned(),
    };
    (path, kind, access)
}
