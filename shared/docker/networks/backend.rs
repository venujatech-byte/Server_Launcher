//! Read Docker resource details and reconcile container attachments.

use super::*;
use crate::docker::{inventory::{remote_snapshot, LIST_SEPARATOR}, DockerCommand};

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

const NETWORK_FORMAT: &str = r#"{"id":{{json .Id}},"name":{{json .Name}},"driver":{{json .Driver}},"scope":{{json .Scope}},"ingress":{{json .Ingress}},"ipam":{{if .IPAM}}{{json .IPAM.Config}}{{else}}null{{end}},"containers":{{json .Containers}},"compose":{{if .Labels}}{{json (index .Labels "com.docker.compose.project")}}{{else}}null{{end}},"default_bridge":{{if .Options}}{{json (index .Options "com.docker.network.bridge.default_bridge")}}{{else}}null{{end}}}"#;
const CONTAINER_FORMAT: &str = r#"{"id":{{json .Id}},"name":{{json .Name}},"state":{{json .State.Status}},"mode":{{json .HostConfig.NetworkMode}},"networks":{{json .NetworkSettings.Networks}}}"#;

pub(super) fn inventory(engine: Engine) -> Result<Inventory, String> {
    const LIST: &[&str] = &["ls", "--no-trunc", "--format", "{{json .ID}}"];
    let list = DockerCommand::new(engine.target(), "network").args(LIST.iter().copied());
    let inspect = DockerCommand::new(engine.target(), "network")
        .args(["inspect", "--format", NETWORK_FORMAT, "--"]);
    let snapshot = remote_snapshot(&engine, list, Some(inspect), CONTAINER_FORMAT).transpose()?;
    let (networks, batched_containers) = if let Some(snapshot) = snapshot {
        let containers = snapshot.attachments
            .ok_or_else(|| "Could not verify container network settings.".to_owned())
            .and_then(|(ids, rows)| checked_containers(&rows, &resource_ids(&ids)?));
        (checked_network_snapshot(&snapshot.rows)?, Some(containers))
    } else {
        let ids = resource_ids(&engine.read("network", LIST)?)?;
        (inspect_networks(&engine, &ids)?, None)
    };
    let containers = if networks.is_empty() {
        Ok(Vec::new())
    } else {
        batched_containers.unwrap_or_else(|| inspect_containers(&engine))
    };
    let counts = containers
        .as_ref()
        .map(|containers| {
            networks
                .iter()
                .map(|network| (network.id.clone(), attachments(network, containers).len()))
                .collect()
        })
        .unwrap_or_default();
    Ok(Inventory {
        networks,
        containers,
        counts,
    })
}

pub(super) fn inspect_networks(engine: &Engine, ids: &[String]) -> Result<Vec<Network>, String> {
    let mut networks = Vec::new();
    for batch in ids.chunks(16) {
        let mut args = vec!["inspect", "--format", NETWORK_FORMAT, "--"];
        for id in batch {
            if !super::super::valid_container_id(id) {
                return Err("Docker returned an invalid network ID.".into());
            }
            args.push(id);
        }
        let output = engine.read("network", &args)?;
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
    let changed = "The inspected networks do not match the inventory. Refresh and try again.";
    let mut expected = requested.iter().map(String::as_str).collect::<HashSet<_>>();
    if expected.len() != requested.len() {
        return Err(changed.into());
    }
    let mut networks = Vec::new();
    for row in parse_json_lines(output)? {
        let network: Network = serde_json::from_value(row)
            .map_err(|_| "Docker returned unreadable network details.".to_owned())?;
        if !expected.remove(network.id.as_str()) {
            return Err(changed.into());
        }
        networks.push(network);
    }
    if !expected.is_empty() {
        return Err(changed.into());
    }
    Ok(networks)
}

pub(super) fn inspect_containers(engine: &Engine) -> Result<Vec<Container>, String> {
    let output = engine.read("ps", &["--all", "--no-trunc", "--format", "{{json .ID}}"])?;
    let ids = resource_ids(&output)?;
    let mut containers = Vec::new();
    for batch in ids.chunks(48) {
        let mut args = vec!["inspect", "--format", CONTAINER_FORMAT, "--"];
        args.extend(batch.iter().map(String::as_str));
        let output = engine.read("container", &args)?;
        containers.extend(checked_containers(&output, batch)?);
    }
    Ok(containers)
}

fn resource_ids(output: &str) -> Result<Vec<String>, String> {
    parse_json_lines(output)?
        .into_iter()
        .map(|id| {
            id.as_str()
                .filter(|id| super::super::valid_container_id(id))
                .map(str::to_owned)
                .ok_or_else(|| "Docker returned an invalid resource ID.".to_owned())
        })
        .collect()
}

pub(super) fn checked_containers(output: &str, requested: &[String]) -> Result<Vec<Container>, String> {
    let changed = "Container inventory changed while checking network attachments. Refresh and try again.";
    let mut expected = requested.iter().map(String::as_str).collect::<HashSet<_>>();
    if expected.len() != requested.len() {
        return Err(changed.into());
    }
    let mut containers = Vec::new();
    for row in parse_json_lines(output)? {
        let container: Container = serde_json::from_value(row)
            .map_err(|_| "Docker returned unreadable container network settings.".to_owned())?;
        if !expected.remove(container.id.as_str()) {
            return Err("Docker returned inconsistent container network settings.".into());
        }
        containers.push(container);
    }
    if !expected.is_empty() {
        return Err(changed.into());
    }
    Ok(containers)
}
