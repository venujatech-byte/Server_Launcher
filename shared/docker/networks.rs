use super::{
    containers::{cell, chip, poll, spawn},
    jobs::{Job, JobEngine, JobOutput, JobQueue, JobState, JobTarget, Preflight},
    page, parse_json_lines, Engine,
};
use egui::{RichText, Ui};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Listed {
    #[serde(rename = "ID")]
    id: String,
}

#[derive(Clone, Deserialize)]
struct Network {
    id: String,
    name: String,
    driver: String,
    scope: Option<String>,
    compose: Option<String>,
    ingress: Option<bool>,
    default_bridge: Option<String>,
    ipam: Option<Vec<Subnet>>,
    containers: Option<BTreeMap<String, Endpoint>>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Subnet {
    subnet: Option<String>,
    gateway: Option<String>,
}

#[derive(Clone, Deserialize)]
struct Endpoint {
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "IPv4Address", default)]
    ipv4: String,
    #[serde(rename = "IPv6Address", default)]
    ipv6: String,
}

impl Network {
    fn system(&self) -> bool {
        matches!(
            self.name.as_str(),
            "bridge" | "host" | "none" | "ingress" | "docker_gwbridge" | "nat"
        ) || matches!(self.driver.as_str(), "null" | "host")
            || self.ingress == Some(true)
            || self.default_bridge.as_deref() == Some("true")
    }

    fn protected(&self) -> Option<&'static str> {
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
struct Container {
    id: String,
    name: String,
    state: String,
    mode: String,
    networks: Option<HashMap<String, Configured>>,
}

#[derive(Deserialize)]
struct Configured {
    #[serde(rename = "NetworkID")]
    id: String,
}

impl Container {
    fn supports_connect(&self) -> bool {
        editable_network_state(&self.state)
            && !matches!(self.mode.as_str(), "host" | "none")
            && !self.mode.starts_with("container:")
    }

    fn uses(&self, network: &Network) -> bool {
        self.networks.as_ref().is_some_and(|networks| {
            networks.iter().any(|(name, configured)| {
                configured.id == network.id || (configured.id.is_empty() && name == &network.name)
            })
        })
    }
}

fn editable_network_state(state: &str) -> bool {
    matches!(state, "created" | "exited" | "running")
}

struct Attachment<'a> {
    id: &'a str,
    name: &'a str,
    state: &'a str,
    endpoint: Option<&'a Endpoint>,
}

fn attachments<'a>(network: &'a Network, containers: &'a [Container]) -> Vec<Attachment<'a>> {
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

struct Inventory {
    networks: Vec<Network>,
    containers: Result<Vec<Container>, String>,
    counts: HashMap<String, usize>,
}

const NETWORK_FORMAT: &str = r#"{"id":{{json .Id}},"name":{{json .Name}},"driver":{{json .Driver}},"scope":{{json .Scope}},"ingress":{{json .Ingress}},"ipam":{{if .IPAM}}{{json .IPAM.Config}}{{else}}null{{end}},"containers":{{json .Containers}},"compose":{{if .Labels}}{{json (index .Labels "com.docker.compose.project")}}{{else}}null{{end}},"default_bridge":{{if .Options}}{{json (index .Options "com.docker.network.bridge.default_bridge")}}{{else}}null{{end}}}"#;
const CONTAINER_FORMAT: &str = r#"{"id":{{json .Id}},"name":{{json .Name}},"state":{{json .State.Status}},"mode":{{json .HostConfig.NetworkMode}},"networks":{{json .NetworkSettings.Networks}}}"#;

fn inventory(engine: Engine) -> Result<Inventory, String> {
    let output = engine.read("network", &["ls", "--no-trunc", "--format", "{{json .}}"])?;
    let ids = parse_json_lines(&output)?
        .into_iter()
        .map(|row| {
            serde_json::from_value::<Listed>(row)
                .map(|list| list.id)
                .map_err(|_| "Docker returned an unreadable network entry.".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let networks = inspect_networks(&engine, &ids)?;
    let containers = if networks.is_empty() {
        Ok(Vec::new())
    } else {
        inspect_containers(&engine)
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

fn inspect_networks(engine: &Engine, ids: &[String]) -> Result<Vec<Network>, String> {
    let mut networks = Vec::new();
    for batch in ids.chunks(16) {
        let mut args = vec!["inspect", "--format", NETWORK_FORMAT, "--"];
        for id in batch {
            if !super::valid_container_id(id) {
                return Err("Docker returned an invalid network ID.".into());
            }
            args.push(id);
        }
        let output = engine.read("network", &args)?;
        let rows = parse_json_lines(&output)?;
        let mut checked = HashSet::new();
        for row in rows {
            let network: Network = serde_json::from_value(row)
                .map_err(|_| "Docker returned unreadable network details.".to_owned())?;
            if !batch.contains(&network.id) || !checked.insert(network.id.clone()) {
                return Err(
                    "The inspected networks do not match the inventory. Refresh and try again."
                        .into(),
                );
            }
            networks.push(network);
        }
        if checked.len() != batch.len() {
            return Err("A network changed during inspection. Refresh and try again.".into());
        }
    }
    Ok(networks)
}

fn inspect_containers(engine: &Engine) -> Result<Vec<Container>, String> {
    let output = engine.read("ps", &["--all", "--no-trunc", "--format", "{{json .ID}}"])?;
    let ids = parse_json_lines(&output)?
        .into_iter()
        .map(|id| {
            id.as_str()
                .filter(|id| super::valid_container_id(id))
                .map(str::to_owned)
                .ok_or_else(|| "Docker returned an invalid container ID.".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut containers = Vec::new();
    for batch in ids.chunks(48) {
        let mut args = vec!["inspect", "--format", CONTAINER_FORMAT, "--"];
        args.extend(batch.iter().map(String::as_str));
        let output = engine.read("container", &args)?;
        let mut checked = HashSet::new();
        for row in parse_json_lines(&output)? {
            let container: Container = serde_json::from_value(row)
                .map_err(|_| "Docker returned unreadable container network settings.".to_owned())?;
            if !batch.contains(&container.id) || !checked.insert(container.id.clone()) {
                return Err("Docker returned inconsistent container network settings.".into());
            }
            containers.push(container);
        }
        if checked.len() != batch.len() {
            return Err("Container inventory changed while checking network attachments. Refresh and try again.".into());
        }
    }
    Ok(containers)
}

#[derive(Default, PartialEq)]
enum Filter {
    #[default]
    All,
    Compose,
    System,
}

#[derive(Clone)]
enum Action {
    Create {
        name: String,
    },
    Remove {
        network: Network,
    },
    Connect {
        network: Network,
        container: Option<(String, String)>,
    },
    Disconnect {
        network: Network,
        container: (String, String),
    },
}

impl Action {
    fn title(&self) -> &'static str {
        match self {
            Self::Create { .. } => "Create Network",
            Self::Remove { .. } => "Remove Network",
            Self::Connect { .. } => "Connect Container",
            Self::Disconnect { .. } => "Disconnect Container",
        }
    }
}

struct Record {
    job: Job,
    prior: JobState,
}

#[derive(Default)]
pub struct Networks {
    target: Option<JobTarget>,
    inventory: Option<Inventory>,
    pending: Option<Receiver<Result<Inventory, String>>>,
    refreshed: Option<Instant>,
    revision: u64,
    error: Option<String>,
    search: String,
    filter: Filter,
    selected: Option<String>,
    form: Option<Action>,
    form_error: Option<String>,
    records: Vec<Record>,
}

impl Networks {
    pub fn count(&self, engine: &Engine) -> Option<usize> {
        (self.target.as_ref() == Some(&engine.job_target()))
            .then(|| {
                self.inventory
                    .as_ref()
                    .map(|inventory| inventory.networks.len())
            })
            .flatten()
    }

    pub fn invalidate(&mut self) {
        self.refreshed = None;
    }

    pub fn close_form(&mut self) {
        self.form = None;
        self.form_error = None;
    }

    pub fn open_create(&mut self, engine: &Engine) {
        self.switch_target(engine.job_target());
        self.open(Action::Create {
            name: String::new(),
        });
    }

    fn open(&mut self, form: Action) {
        self.form = Some(form);
        self.form_error = None;
    }

    fn switch_target(&mut self, target: JobTarget) {
        if self.target.as_ref() != Some(&target) {
            let records = std::mem::take(&mut self.records);
            *self = Self {
                target: Some(target),
                records,
                ..Self::default()
            };
        }
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        engine_name: &str,
        revision: u64,
        queue: &mut JobQueue,
        stale: bool,
    ) -> Option<String> {
        let target = engine.job_target();
        self.switch_target(target.clone());
        let mut busy = false;
        let mut changed = false;
        let mut latest = None;
        for record in &mut self.records {
            let job = record.job.snapshot();
            if job.target != target {
                continue;
            }
            if matches!(job.state, JobState::Queued | JobState::Running) {
                busy = true;
                ui.ctx().request_repaint_after(Duration::from_millis(250));
            } else if record.prior != job.state {
                changed = true;
            }
            record.prior = job.state;
            latest = Some(job);
        }
        if changed {
            self.invalidate();
        }
        if let Some(job) = latest {
            let state = match job.state {
                JobState::Queued => "Queued",
                JobState::Running => "Running",
                JobState::Succeeded => "Succeeded",
                JobState::Failed => "Failed",
                JobState::Canceled => "Canceled",
                JobState::Unknown => "Outcome unknown. Refresh before trying again.",
            };
            ui.label(format!("Network {} · {state}", job.operation));
            if job.state == JobState::Failed {
                ui.colored_label(page::theme(ui).danger, if job.output.trim().is_empty() {
                    "Docker refused the network operation. Refresh and check the selected network and container."
                } else { job.output.trim() });
            }
        }
        if let Some(result) = poll(&mut self.pending) {
            match result {
                Ok(inventory) => {
                    if self.selected.as_ref().is_some_and(|id| {
                        !inventory.networks.iter().any(|network| &network.id == id)
                    }) {
                        self.selected = None;
                        self.close_form();
                    }
                    self.inventory = Some(inventory);
                    self.error = None;
                }
                Err(error) => self.error = Some(error),
            }
        }
        if self.pending.is_none() && (self.refreshed.is_none() || self.revision != revision) {
            let delay = self.refreshed.map_or(Duration::ZERO, |time| {
                Duration::from_secs(2).saturating_sub(time.elapsed())
            });
            if delay.is_zero() {
                self.refreshed = Some(Instant::now());
                self.revision = revision;
                self.pending = Some(spawn(ui, engine, inventory));
            } else {
                ui.ctx().request_repaint_after(delay);
            }
        }

        let blocked = stale || busy || self.error.is_some();
        let (mut selection, mut action, mut focus) = (None, None, None);
        page::resource_panes(ui, 0.55, |ui, pane, height| match pane {
            page::Pane::List => selection = self.list(ui, height),
            page::Pane::Detail => (action, focus) = self.details(ui, height, blocked),
        });
        if let Some(id) = selection {
            if self.selected.as_deref() != Some(&id) {
                self.close_form();
            }
            self.selected = Some(id);
        }
        if let Some(action) = action {
            self.open(action);
        }
        self.confirm(ui, engine, engine_name, queue, blocked);
        focus
    }

    fn list(&mut self, ui: &mut Ui, height: f32) -> Option<String> {
        let mut selection = None;
        panel(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Search networks")
                        .desired_width(145.0),
                );
                ui.selectable_value(&mut self.filter, Filter::All, "All");
                ui.selectable_value(&mut self.filter, Filter::Compose, "Compose");
                ui.selectable_value(&mut self.filter, Filter::System, "System");
            });
            if let Some(error) = &self.error {
                ui.colored_label(page::theme(ui).danger, error);
            }
            let Some(inventory) = &self.inventory else {
                if self.pending.is_some() {
                    ui.spinner();
                }
                return;
            };
            if inventory.networks.is_empty() {
                ui.label("No networks on this engine.");
                return;
            }
            let widths = [
                ui.available_width() * 0.29,
                ui.available_width() * 0.18,
                ui.available_width() * 0.24,
            ];
            ui.horizontal_wrapped(|ui| {
                for (label, width) in ["NETWORK", "DRIVER", "SUBNET"].into_iter().zip(widths) {
                    cell(ui, label, width, page::theme(ui).text_muted);
                }
                ui.label(RichText::new("CONTAINERS").color(page::theme(ui).text_muted));
            });
            let query = self.search.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .id_salt("docker-network-list")
                .max_height((height - 78.0).max(55.0))
                .show(ui, |ui| {
                    let mut index = 0;
                    for network in &inventory.networks {
                        if !network.name.to_lowercase().contains(&query)
                            || (self.filter == Filter::System && !network.system())
                            || (self.filter == Filter::Compose && compose(network).is_none())
                        {
                            continue;
                        }
                        let selected = self.selected.as_deref() == Some(&network.id);
                        let fill = if selected {
                            page::theme(ui).bg_card_active
                        } else if index % 2 == 0 {
                            page::theme(ui).bg_subtle
                        } else {
                            page::theme(ui).bg_card
                        };
                        index += 1;
                        ui.push_id(&network.id, |ui| {
                            egui::Frame::none()
                                .fill(fill)
                                .rounding(6.0)
                                .inner_margin(5.0)
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        let name = egui::Label::new(
                                            RichText::new(&network.name).strong().color(page::theme(ui).text_primary),
                                        )
                                        .truncate()
                                        .sense(egui::Sense::click());
                                        if ui
                                            .add_sized([widths[0], 22.0], name)
                                            .on_hover_text(&network.name)
                                            .clicked()
                                        {
                                            selection = Some(network.id.clone());
                                        }
                                        cell(ui, &network.driver, widths[1], page::theme(ui).text_primary);
                                        cell(ui, &subnet_text(network), widths[2], page::theme(ui).text_primary);
                                        if let Some(count) = inventory.counts.get(&network.id) {
                                            ui.label(count.to_string());
                                        } else {
                                            ui.label("Unknown");
                                        }
                                        if network.system() {
                                            chip(ui, "System", page::theme(ui).text_muted);
                                        }
                                    });
                                });
                        });
                    }
                    if index == 0 {
                        ui.label("No networks match these filters.");
                    }
                });
        });
        selection
    }

    fn details(&self, ui: &mut Ui, height: f32, blocked: bool) -> (Option<Action>, Option<String>) {
        let mut action = None;
        let mut focus = None;
        panel(ui, |ui| {
            let Some((id, inventory)) = self.selected.as_ref().zip(self.inventory.as_ref()) else {
                ui.label("Select a network to inspect it.");
                return;
            };
            let Some(network) = inventory.networks.iter().find(|network| &network.id == id) else {
                return;
            };
            let containers = inventory.containers.as_deref().unwrap_or(&[]);
            let attached = attachments(network, containers);
            let attached_ids = attached.iter().map(|row| row.id).collect::<HashSet<_>>();
            let unavailable = if blocked {
                Some("Wait for the engine connection and any network job to finish.")
            } else if inventory.containers.is_err() {
                Some("Verify container attachments first.")
            } else {
                network.protected()
            };

            ui.label(
                RichText::new(&network.name)
                    .text_style(egui::TextStyle::Heading)
                    .strong()
                    .color(page::theme(ui).text_primary),
            );
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        network.driver,
                        network.scope.as_deref().unwrap_or("Unknown")
                    ))
                    .color(page::theme(ui).text_muted),
                );
                if let Some(project) = compose(network) {
                    chip(ui, &format!("Compose project: {project}"), page::theme(ui).text_muted);
                }
            });
            ui.horizontal_wrapped(|ui| {
                let candidates = containers.iter().any(|container| {
                    container.supports_connect() && !attached_ids.contains(container.id.as_str())
                });
                let connect_reason = unavailable.or_else(|| {
                    (!candidates).then_some("No eligible container is available.")
                });
                if ui
                    .add_enabled(
                        connect_reason.is_none(),
                        egui::Button::new("Connect container"),
                    )
                    .on_disabled_hover_text(connect_reason.unwrap_or_default())
                    .clicked()
                {
                    action = Some(Action::Connect {
                        network: network.clone(),
                        container: None,
                    });
                }
                let remove_reason = unavailable.or_else(|| {
                    (!attached.is_empty()).then_some(
                        "Disconnect the attached containers before removing this network.",
                    )
                });
                if ui
                    .add_enabled(remove_reason.is_none(), egui::Button::new("Remove network"))
                    .on_disabled_hover_text(remove_reason.unwrap_or_default())
                    .clicked()
                {
                    action = Some(Action::Remove {
                        network: network.clone(),
                    });
                }
            });
            if let Some(reason) = network.protected() {
                ui.label(RichText::new(reason).color(page::theme(ui).text_muted));
            }
            if let Err(error) = &inventory.containers {
                ui.colored_label(
                    page::theme(ui).warning,
                    format!("Could not verify all network attachments: {error}"),
                );
            }
            egui::ScrollArea::vertical()
                .id_salt("docker-network-details")
                .max_height((height - 122.0).max(55.0))
                .show(ui, |ui| {
                    tile(ui, "Subnet", &subnet_text(network));
                    let gateways = network
                        .ipam
                        .iter()
                        .flatten()
                        .filter_map(|entry| entry.gateway.as_deref())
                        .filter(|value| !value.is_empty())
                        .collect::<Vec<_>>()
                        .join(", ");
                    tile(
                        ui,
                        "Gateway",
                        if gateways.is_empty() {
                            "Unavailable"
                        } else {
                            &gateways
                        },
                    );
                    ui.label(
                        RichText::new("Attached containers")
                            .strong()
                            .color(page::theme(ui).text_primary),
                    );
                    if attached.is_empty() && inventory.containers.is_ok() {
                        ui.label("No attached containers.");
                    } else if !attached.is_empty() {
                        ui.colored_label(
                            page::theme(ui).warning,
                            "Removal is blocked while containers are attached.",
                        );
                    }
                    for row in &attached {
                        ui.push_id(row.id, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(row.name).strong().color(page::theme(ui).text_primary));
                                chip(
                                    ui,
                                    row.state,
                                    if row.state == "running" {
                                        page::theme(ui).success
                                    } else {
                                        page::theme(ui).text_muted
                                    },
                                );
                                let reason = unavailable.or_else(|| {
                                    (!editable_network_state(row.state))
                                        .then_some("This container’s current state prevents disconnecting it.")
                                });
                                if ui
                                    .add_enabled(reason.is_none(), egui::Button::new("Disconnect"))
                                    .on_disabled_hover_text(reason.unwrap_or_default())
                                    .clicked()
                                {
                                    action = Some(Action::Disconnect {
                                        network: network.clone(),
                                        container: (row.id.into(), row.name.into()),
                                    });
                                }
                                if super::valid_container_id(row.id)
                                    && ui.button("View container").clicked()
                                {
                                    focus = Some(row.id.into());
                                }
                            });
                            if let Some(endpoint) = row.endpoint {
                                let addresses = [endpoint.ipv4.as_str(), endpoint.ipv6.as_str()]
                                    .into_iter()
                                    .filter(|address| !address.is_empty())
                                    .collect::<Vec<_>>()
                                    .join(" · ");
                                if !addresses.is_empty() {
                                    ui.label(RichText::new(addresses).color(page::theme(ui).text_muted));
                                }
                            } else {
                                ui.label(RichText::new("Configured attachment").color(page::theme(ui).text_muted));
                            }
                        });
                    }
                });
        });
        (action, focus)
    }

    fn confirm(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        blocked: bool,
    ) {
        let Some(form) = &mut self.form else { return };
        let title = form.title();
        let mut close = false;
        let mut submitted = None;
        egui::Window::new(title)
            .id(egui::Id::new("docker-network-confirm"))
            .collapsible(false)
            .show(ui.ctx(), |ui| {
                ui.label(engine_name);
                let ready = match form {
                    Action::Create { name } => {
                        ui.label("Name");
                        ui.add(
                            egui::TextEdit::singleline(name)
                                .hint_text("application-network")
                                .char_limit(255),
                        );
                        ui.label("Driver: bridge. Docker assigns the subnet and gateway.");
                        true
                    }
                    Action::Remove { network } => {
                        ui.label(RichText::new(&network.name).strong());
                        ui.colored_label(
                            page::theme(ui).warning,
                            "Removing this network deletes its configuration.",
                        );
                        true
                    }
                    Action::Connect { network, container } => {
                        ui.label(RichText::new(&network.name).strong());
                        let candidates = self
                            .inventory
                            .as_ref()
                            .and_then(|inventory| inventory.containers.as_ref().ok());
                        let live = candidates.map_or(&[][..], Vec::as_slice);
                        let attached = attachments(network, live);
                        let attached_ids =
                            attached.iter().map(|row| row.id).collect::<HashSet<_>>();
                        egui::ComboBox::from_id_salt("network-connect-container")
                            .selected_text(
                                container
                                    .as_ref()
                                    .map_or("Select a container", |(_, name)| name.as_str()),
                            )
                            .show_ui(ui, |ui| {
                                for row in live.iter().filter(|row| {
                                    row.supports_connect()
                                        && !attached_ids.contains(row.id.as_str())
                                }) {
                                    let name = row.name.trim_start_matches('/');
                                    ui.selectable_value(
                                        container,
                                        Some((row.id.clone(), name.into())),
                                        format!("{name} · {}", row.state),
                                    );
                                }
                            });
                        container.is_some()
                    }
                    Action::Disconnect {
                        network,
                        container: (_, name),
                    } => {
                        ui.label(RichText::new(format!("{name} · {}", network.name)).strong());
                        ui.colored_label(
                            page::theme(ui).warning,
                            "Disconnecting can interrupt traffic to this container.",
                        );
                        true
                    }
                };
                if let Some(error) = &self.form_error {
                    ui.colored_label(page::theme(ui).danger, error);
                }
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                    if ui
                        .add_enabled(ready && !blocked, egui::Button::new(title))
                        .on_disabled_hover_text(
                            "Select an eligible container and wait for the engine connection.",
                        )
                        .clicked()
                    {
                        match submit(engine, queue, form) {
                            Ok(job) => {
                                submitted = Some(job);
                                close = true;
                            }
                            Err(error) => self.form_error = Some(error),
                        }
                    }
                });
            });
        if let Some(job) = submitted {
            self.records.push(Record {
                job,
                prior: JobState::Queued,
            });
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        if close {
            self.close_form();
        }
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

fn submit(engine: &Engine, queue: &mut JobQueue, form: &Action) -> Result<Job, String> {
    let target = engine.clone();
    let preflight: Preflight;
    let args = match form {
        Action::Create { name } => {
            let name = name.trim();
            if !valid_name(name) {
                return Err("Enter a network name using letters, numbers, dots, underscores, or hyphens. Start with a letter or number.".into());
            }
            if matches!(
                name,
                "bridge" | "host" | "none" | "ingress" | "docker_gwbridge" | "nat"
            ) {
                return Err("Choose a name that does not identify a Docker system network.".into());
            }
            let requested = name.to_owned();
            preflight = Box::new(move || {
                let filter = format!("name={requested}");
                let output = target.read(
                    "network",
                    &["ls", "--filter", &filter, "--format", "{{json .Name}}"],
                )?;
                if parse_json_lines(&output)?
                    .iter()
                    .any(|name| name.as_str() == Some(&requested))
                {
                    return Err(
                        "A network with this name already exists on the selected engine.".into(),
                    );
                }
                Ok(())
            });
            vec!["create", "--driver", "bridge", "--", name]
        }
        _ => {
            let (network, operation, container) = match form {
                Action::Remove { network } => (network, "rm", None),
                Action::Connect {
                    network,
                    container: Some((id, _)),
                } => (network, "connect", Some(id)),
                Action::Disconnect {
                    network,
                    container: (id, _),
                } => (network, "disconnect", Some(id)),
                _ => return Err("Select a container first.".into()),
            };
            if !super::valid_container_id(&network.id)
                || container.is_some_and(|id| !super::valid_container_id(id))
            {
                return Err("The selected network or container ID is invalid.".into());
            }
            if let Some(reason) = network.protected() {
                return Err(reason.into());
            }
            let expected = network.id.clone();
            let selected = container.cloned();
            preflight =
                Box::new(move || verify_action(&target, &expected, operation, selected.as_deref()));
            let mut args = vec![operation, "--", &network.id];
            if let Some(id) = container {
                args.push(id);
            }
            args
        }
    };
    queue
        .submit_checked(
            match engine {
                Engine::Local(target) => JobEngine::Local(target),
                Engine::Remote(engine) => JobEngine::Ssh(engine),
            },
            "network",
            &args,
            Duration::from_secs(90),
            JobOutput::Redact(Vec::new()),
            Some(preflight),
        )
        .map_err(|error| error.to_string())
}

fn verify_action(
    engine: &Engine,
    id: &str,
    operation: &str,
    selected: Option<&str>,
) -> Result<(), String> {
    let networks = inspect_networks(engine, &[id.to_owned()])?;
    let network = networks
        .first()
        .ok_or("The selected network no longer exists.")?;
    if let Some(reason) = network.protected() {
        return Err(reason.into());
    }
    let containers = inspect_containers(engine)?;
    let attached = attachments(network, &containers);
    if operation == "rm" {
        if !attached.is_empty() {
            return Err(format!(
                "Removal blocked. Attached containers: {}.",
                attached
                    .iter()
                    .map(|row| row.name)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    } else {
        let id = selected.ok_or("Select a container first.")?;
        let container = containers
            .iter()
            .find(|container| container.id == id)
            .ok_or("The selected container no longer exists.")?;
        let member = attached.iter().any(|row| row.id == id);
        if operation == "connect" && (!container.supports_connect() || member) {
            return Err(
                "The container is already attached or cannot be connected in its current state."
                    .into(),
            );
        }
        if operation == "disconnect" && (!editable_network_state(&container.state) || !member) {
            return Err(
                "The selected container must be attached and in a state that supports disconnecting.".into(),
            );
        }
    }
    Ok(())
}

fn compose(network: &Network) -> Option<&str> {
    network
        .compose
        .as_deref()
        .filter(|project| !project.is_empty())
}

fn subnet_text(network: &Network) -> String {
    let list = network
        .ipam
        .iter()
        .flatten()
        .filter_map(|entry| entry.subnet.as_deref())
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    if list.is_empty() {
        "—".into()
    } else {
        list.join(", ")
    }
}

fn panel(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    egui::Frame::none()
        .fill(page::theme(ui).bg_card)
        .rounding(12.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}

fn tile(ui: &mut Ui, label: &str, value: &str) {
    egui::Frame::none()
        .fill(page::theme(ui).bg_subtle)
        .rounding(7.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(label).color(page::theme(ui).text_muted));
            ui.label(RichText::new(value).color(page::theme(ui).text_primary));
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network(name: &str) -> Network {
        serde_json::from_value(serde_json::json!({
            "id":"a".repeat(64), "name":name, "driver":"bridge", "scope":"local",
            "containers":null
        }))
        .unwrap()
    }

    #[test]
    fn system_and_nonlocal_networks_are_protected() {
        assert!(network("bridge").protected().is_some());
        assert!(network("none").protected().is_some());
        let mut network = network("project_default");
        assert!(network.protected().is_none());
        network.scope = Some("swarm".into());
        assert!(network.protected().is_some());
    }

    #[test]
    fn configured_stopped_containers_are_still_attachments() {
        let network = network("project_default");
        let container: Container = serde_json::from_value(serde_json::json!({
            "id": "b".repeat(64), "name": "/app", "state": "exited", "mode": "project_default",
            "networks": {"project_default": {"NetworkID": network.id}}
        }))
        .unwrap();
        let containers = [container];
        assert!(containers[0].supports_connect());
        let list = attachments(&network, &containers);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "app");
        assert!(list[0].endpoint.is_none());
    }

    #[test]
    fn network_editing_allows_created_and_exited_but_blocks_transitions() {
        for state in ["created", "running", "exited"] {
            assert!(editable_network_state(state), "{state}");
        }
        for state in ["paused", "restarting", "removing", "dead", "Unknown"] {
            assert!(!editable_network_state(state), "{state}");
        }
    }

    #[test]
    fn network_names_cannot_be_cli_flags() {
        assert!(valid_name("app_bridge"));
        assert!(!valid_name("--force"));
        assert!(!valid_name("a b"));
    }
}
