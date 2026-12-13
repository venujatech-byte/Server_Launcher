//! Reads container records and interprets inspected ports and mounts.

use crate::docker::{
    engine::{bounded_batches, decode_read, read_failure},
    parsers::{json_rows, resource_ids, resource_rows, verified_rows},
    valid_container_id, Engine, ProbeFailure, SshDockerFailure,
};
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
    #[serde(skip)]
    port_text: std::cell::OnceCell<String>,
    #[serde(skip)]
    scope: std::cell::OnceCell<(bool, Option<&'static str>)>,
}

impl Container {
    pub(super) fn scope(&self) -> (bool, Option<&'static str>) {
        *self.scope.get_or_init(|| {
            let public = public_summary(&self.ports);
            (public, port_scope(&self.ports, public))
        })
    }

    pub(super) fn port_text(&self) -> &str {
        if self.ports.is_empty() {
            return "—";
        }
        self.port_text.get_or_init(|| {
            let mut text = String::with_capacity(self.ports.len());
            for (index, port) in self.ports.split(", ").enumerate() {
                if index > 0 {
                    text.push_str(", ");
                }
                if let Some((host, target)) = port.split_once("->") {
                    text.push_str(host);
                    text.push_str(" → ");
                    text.push_str(target.strip_suffix("/tcp").unwrap_or(target));
                } else {
                    text.push_str(port);
                }
            }
            text
        })
    }

    pub(super) fn is_stopped(&self) -> bool {
        matches!(self.state.as_str(), "exited" | "dead" | "created")
    }
}

const LIST_FORMAT: &str = concat!(
    r#"{"ID":{{json .ID}},"Names":{{json .Names}},"Image":{{json .Image}},"#,
    r#""State":{{json .State}},"Status":{{json .Status}},"Ports":{{json .Ports}}}"#,
);

pub(super) fn inventory(engine: Engine, cancel: &AtomicBool) -> Result<Vec<Container>, String> {
    read_inventory(|args| engine.read_bytes("ps", args, Some(cancel)))
}

fn read_inventory(
    mut read: impl FnMut(&[&str]) -> Result<Vec<u8>, SshDockerFailure>,
) -> Result<Vec<Container>, String> {
    let flags = ["--all", "--no-trunc", "--format", LIST_FORMAT];
    match read(&flags) {
        Err(SshDockerFailure::Docker(ProbeFailure::OutputLimit)) => {}
        result => {
            let output = decode_read(result.map_err(read_failure)?)?;
            return resource_rows(&output, |row: &Container| &row.id);
        }
    }
    // Pin each page to full IDs. A disappearing container invalidates the snapshot.
    let ids = read(&["--all", "--no-trunc", "--format", "{{json .ID}}"]).map_err(read_failure)?;
    let ids = resource_ids(&decode_read(ids)?)?;
    let mut rows = Vec::with_capacity(ids.len());
    let mut remaining = 32 * 1024 * 1024usize;
    for page in bounded_batches(&ids, 256, |batch| {
        let filters = batch.iter().map(|id| format!("--filter=id={id}")).collect::<Vec<_>>();
        let mut args = flags.to_vec();
        args.extend(filters.iter().map(String::as_str));
        read(&args)
    }) {
        let (batch, output) = page?;
        remaining = remaining.checked_sub(output.len())
            .ok_or("Container inventory exceeds the 32 MiB paged read limit.")?;
        rows.extend(verified_rows(json_rows::<Container>(&output), batch, |row| &row.id,
            "Container inventory changed while loading. Refresh and try again.")?);
    }
    Ok(rows)
}

#[test]
fn direct_container_lists_require_unique_full_ids() {
    let row = |id: &str| serde_json::json!({"ID":id,"Names":"db","Image":"db","State":"running"}).to_string();
    let list = |text: &str| read_inventory(|_| Ok(text.as_bytes().to_vec()));
    let valid = row(&"a".repeat(64));
    assert_eq!(list(&valid).unwrap().len(), 1);
    assert!(list(&row("short")).is_err());
    assert!(list(&format!("{valid}\n{valid}")).is_err());
}

#[test]
fn oversized_container_lists_require_every_id_before_publication() {
    let id = "a".repeat(64);
    let row = serde_json::json!({"ID":id,"Names":"db","Image":"db","State":"running"});
    for missing in [false, true] {
        let mut calls = 0;
        let result = read_inventory(|args| {
            calls += 1;
            match calls {
                1 => Err(SshDockerFailure::Docker(ProbeFailure::OutputLimit)),
                2 => Ok(serde_json::to_vec(&id).unwrap()),
                _ => {
                    assert_eq!(args[4], format!("--filter=id={id}"));
                    Ok(if missing { Vec::new() } else { serde_json::to_vec(&row).unwrap() })
                }
            }
        });
        assert_eq!(calls, 3);
        assert_eq!(result.is_err(), missing);
    }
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
