//! Read Docker resource details and reconcile container attachments.

use crate::docker::inventory::{remote_containers, CONTAINER_IDS};
use super::*;
use std::sync::atomic::AtomicBool;
use crate::docker::{inventory::{remote_snapshot, LIST_SEPARATOR}, parsers::{json_rows, resource_ids, verified_rows}, DockerCommand};

#[derive(Clone, Deserialize)]
pub(super) struct Network {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) driver: String,
    pub(super) scope: Option<String>,
    pub(super) compose: Option<String>,
    ingress: Option<bool>,
    default_bridge: Option<String>,
    pub(super) ipam: Option<Vec<Subnet>>,
    // Explicit null means empty. A missing field cannot prove non-use.
    #[serde(deserialize_with = "Option::deserialize")]
    containers: Option<BTreeMap<String, Endpoint>>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Subnet {
    pub(super) subnet: Option<String>,
    pub(super) gateway: Option<String>,
}

#[derive(Clone, Deserialize)]
pub(super) struct Endpoint {
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "IPv4Address", default)]
    pub(super) ipv4: String,
    #[serde(rename = "IPv6Address", default)]
    pub(super) ipv6: String,
}

impl Network {
    pub(super) fn system(&self) -> bool {
        matches!(
            self.name.as_str(),
            "bridge" | "host" | "none" | "ingress" | "docker_gwbridge" | "nat"
        ) || matches!(self.driver.as_str(), "null" | "host")
            || self.ingress == Some(true)
            || self.default_bridge.as_deref() == Some("true")
    }

    pub(super) fn protected(&self) -> Option<&'static str> {
        if self.system() {
            Some("Docker system networks are protected.")
        } else if self.scope.as_deref() != Some("local") {
            Some("This app changes only local Docker networks.")
        } else {
            None
        }
    }
}

#[derive(Deserialize)]
pub(super) struct Container {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) state: String,
    mode: String,
    // Explicit null means empty. A missing field cannot prove non-use.
    #[serde(deserialize_with = "Option::deserialize")]
    networks: Option<HashMap<String, Configured>>,
}

#[derive(Deserialize)]
struct Configured {
    #[serde(rename = "NetworkID")]
    id: String,
}

impl Container {
    pub(super) fn supports_connect(&self) -> bool {
        editable_network_state(&self.state)
            && !matches!(self.mode.as_str(), "host" | "none")
            && !self.mode.starts_with("container:")
    }

    pub(super) fn uses(&self, network: &Network) -> bool {
        self.networks.as_ref().is_some_and(|networks| {
            networks.iter().any(|(name, configured)| {
                configured.id == network.id || (configured.id.is_empty() && name == &network.name)
            })
        })
    }
}

pub(super) fn editable_network_state(state: &str) -> bool {
    matches!(state, "created" | "exited" | "running")
}

pub(super) struct Attachment<'a> {
    pub(super) id: &'a str,
    pub(super) name: &'a str,
    pub(super) state: &'a str,
    pub(super) endpoint: Option<&'a Endpoint>,
}

pub(super) fn attachments<'a>(network: &'a Network, containers: &'a [Container]) -> Vec<Attachment<'a>> {
    let mut result = BTreeMap::new();
    let by_id = containers
        .iter()
        .map(|container| (container.id.as_str(), container))
        .collect::<HashMap<_, _>>();
    for (id, endpoint) in network.containers.iter().flatten() {
        let container = by_id.get(id.as_str()).copied();
        result.insert(
            id.as_str(),
            Attachment {
                id,
                name: container.map_or(
                    if endpoint.name.is_empty() {
                        "Unknown container"
                    } else {
                        &endpoint.name
                    },
                    |container| container.name.trim_start_matches('/'),
                ),
                state: container.map_or("Unknown", |container| container.state.as_str()),
                endpoint: Some(endpoint),
            },
        );
    }
    for container in containers
        .iter()
        .filter(|container| container.uses(network))
    {
        result.entry(container.id.as_str()).or_insert(Attachment {
            id: &container.id,
            name: container.name.trim_start_matches('/'),
            state: &container.state,
            endpoint: None,
        });
    }
    result.into_values().collect()
}

pub(super) struct Inventory {
    pub(super) networks: Vec<Network>,
    pub(super) containers: Result<Vec<Container>, String>,
    pub(super) counts: HashMap<String, usize>,
}

pub(super) fn attachment_counts(
    networks: &[Network], containers: &[Container],
) -> HashMap<String, usize> {
    let mut by_id: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut by_name: HashMap<&str, Vec<&str>> = HashMap::new();
    for container in containers {
        for (name, configured) in container.networks.iter().flatten() {
            if configured.id.is_empty() {
                by_name.entry(name).or_default().push(&container.id);
            } else {
                by_id.entry(&configured.id).or_default().push(&container.id);
            }
        }
    }
    let mut unique = HashSet::new();
    networks.iter().map(|network| {
        unique.clear();
        unique.extend(network.containers.iter().flat_map(BTreeMap::keys).map(String::as_str));
        for ids in [by_id.get(network.id.as_str()), by_name.get(network.name.as_str())].into_iter().flatten() {
            unique.extend(ids.iter().copied());
        }
        (network.id.clone(), unique.len())
    }).collect()
}

const NETWORK_FORMAT: &str = r#"{"id":{{json .Id}},"name":{{json .Name}},"driver":{{json .Driver}},"scope":{{json .Scope}},"ingress":{{json .Ingress}},"ipam":{{if .IPAM}}{{json .IPAM.Config}}{{else}}null{{end}},"containers":{{json .Containers}},"compose":{{if .Labels}}{{json (index .Labels "com.docker.compose.project")}}{{else}}null{{end}},"default_bridge":{{if .Options}}{{json (index .Options "com.docker.network.bridge.default_bridge")}}{{else}}null{{end}}}"#;
// A stopped container may have only the network name, so preserve both keys.
const CONTAINER_FORMAT: &str = concat!(
    r#"{"id":{{json .Id}},"name":{{json .Name}},"state":{{json .State.Status}},"#,
    r#""mode":{{json .HostConfig.NetworkMode}},"networks":{ "#,
    r#"{{$sep := ""}}{{range $name, $net := .NetworkSettings.Networks}}"#,
    r#"{{$sep}}{{json $name}}:{"NetworkID":{{json $net.NetworkID}}}{{$sep = ","}}{{end}}}}"#,
);

pub(super) fn inventory(engine: Engine, cancel: &AtomicBool) -> Result<Inventory, String> {
    const LIST: &[&str] = &["ls", "--no-trunc", "--format", "{{json .ID}}"];
    let list = DockerCommand::new(engine.target(), "network").args(LIST.iter().copied());
    let inspect = DockerCommand::new(engine.target(), "network")
        .args(["inspect", "--format", NETWORK_FORMAT, "--"]);
    let snapshot = remote_snapshot(&engine, list, Some(inspect), CONTAINER_FORMAT, cancel)?;
    let (networks, batched_containers) = if let Some(output) = snapshot {
        let snapshot = crate::docker::inventory::split_snapshot(&output)?;
        let containers = snapshot.attachments
            .ok_or_else(|| "Could not verify container network settings.".to_owned())
            .and_then(|(ids, rows)| checked_containers(rows, &resource_ids(ids)?));
        (checked_network_snapshot(snapshot.rows)?, Some(containers))
    } else {
        let ids = resource_ids(&engine.read("network", LIST, cancel)?)?;
        (inspect_networks(&engine, &ids, cancel)?, None)
    };
    let containers = if networks.is_empty() {
        Ok(Vec::new())
    } else {
        batched_containers.unwrap_or_else(|| read_containers(&engine, cancel))
    };
    let counts = containers
        .as_ref()
        .map(|containers| attachment_counts(&networks, containers))
        .unwrap_or_default();
    Ok(Inventory {
        networks,
        containers,
        counts,
    })
}

pub(super) fn inspect_networks(engine: &Engine, ids: &[String], cancel: &AtomicBool) -> Result<Vec<Network>, String> {
    let mut networks = Vec::new();
    if ids.iter().any(|id| !super::super::valid_container_id(id)) {
        return Err("Docker returned an invalid network ID.".into());
    }
    for result in engine.inspect_batches("network", ids, 16, NETWORK_FORMAT, cancel) {
        let (batch, output) = result?;
        networks.extend(checked_networks(&output, batch)?);
    }
    Ok(networks)
}

pub(super) fn checked_network_snapshot(output: &str) -> Result<Vec<Network>, String> {
    let (ids, rows) = output.split_once(LIST_SEPARATOR)
        .ok_or("Docker returned incomplete network inventory.")?;
    checked_networks(rows, &resource_ids(ids)?)
}

fn checked_networks(output: &str, requested: &[String]) -> Result<Vec<Network>, String> {
    let rows = json_rows::<Network>(output)
        .map(|row| row.map_err(|error| format!("Docker returned unreadable network details. {error}")));
    verified_rows(rows, requested, |row| &row.id, "The inspected networks do not match the inventory. Refresh and try again.")
}

pub(super) fn inspect_containers(engine: &Engine, cancel: &AtomicBool) -> Result<Vec<Container>, String> {
    if let Some(rows) = remote_containers(engine, cancel, &CONTAINER_IDS, CONTAINER_FORMAT, checked_containers)? {
        return Ok(rows);
    }
    read_containers(engine, cancel)
}

fn read_containers(engine: &Engine, cancel: &AtomicBool) -> Result<Vec<Container>, String> {
    let output = engine.read("ps", &CONTAINER_IDS, cancel)?;
    let ids = resource_ids(&output)?;
    let mut containers = Vec::new();
    for result in engine.inspect_batches("container", &ids, 48, CONTAINER_FORMAT, cancel) {
        let (batch, output) = result?;
        containers.extend(checked_containers(&output, batch)?);
    }
    Ok(containers)
}

pub(super) fn checked_containers(output: &str, requested: &[String]) -> Result<Vec<Container>, String> {
    let rows = json_rows::<Container>(output)
        .map(|row| row.map_err(|error| format!("Docker returned unreadable container network settings. {error}")));
    let containers = verified_rows(rows, requested, |row| &row.id, "Container inventory changed while checking network attachments. Refresh and try again.")?;
    for (name, configured) in containers.iter().flat_map(|row| row.networks.iter().flatten()) {
        // Stopped containers can retain only a name. Never treat a damaged ID as a different network.
        let id = &configured.id;
        if name.trim().is_empty() || name.chars().any(char::is_control)
            || (!id.is_empty() && !super::super::valid_container_id(id))
        {
            return Err("Docker returned an invalid network attachment. Refresh and try again.".into());
        }
    }
    Ok(containers)
}
