use super::{
    containers::{cell, chip, poll, spawn},
    events::EventState,
    jobs::{JobQueue, JobSnapshot, JobState, JobTarget, Probe},
    page, parse_json_lines, Engine,
};
use egui::{RichText, Ui};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::mpsc::Receiver,
    time::{Duration, SystemTime},
};

#[derive(Default, Eq, PartialEq)]
enum Filter {
    #[default]
    All,
    Active,
    Succeeded,
    Failed,
    Unknown,
}

impl Filter {
    fn matches(&self, state: JobState) -> bool {
        match self {
            Self::All => true,
            Self::Active => active(state),
            Self::Succeeded => state == JobState::Succeeded,
            Self::Failed => state == JobState::Failed,
            Self::Unknown => state == JobState::Unknown,
        }
    }
}

#[derive(Default)]
struct Check {
    epoch: u64,
    pending: Option<Receiver<Result<String, String>>>,
    result: Option<(SystemTime, String)>,
}

#[derive(Default)]
pub struct JobsView {
    filter: Filter,
    search: String,
    selected: Option<u64>,
    connection: Option<(JobTarget, u64)>,
    epoch: u64,
    checks: HashMap<u64, Check>,
}

impl JobsView {
    pub fn disconnected(&mut self) {
        self.connection = None;
    }

    pub fn reconcile(
        &mut self,
        ui: &Ui,
        jobs: &JobQueue,
        connection: Option<(&Engine, EventState)>,
    ) {
        let records = jobs.records();
        if records.iter().any(|job| active(job.snapshot().state)) {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        self.checks
            .retain(|id, _| records.iter().any(|job| job.snapshot().id == *id));
        for check in self.checks.values_mut() {
            if let Some(result) = poll(&mut check.pending) {
                let message = result.unwrap_or_else(|error| error);
                check.result = Some((SystemTime::now(), message));
            }
        }
        let Some((engine, events)) = connection.filter(|(_, events)| events.live) else {
            self.disconnected();
            return;
        };
        let target = engine.job_target();
        let identity = (target.clone(), events.connections);
        if self.connection.as_ref() != Some(&identity) {
            self.epoch = self.epoch.saturating_add(1);
            self.connection = Some(identity);
        }
        let mut slots = 3_usize.saturating_sub(
            self.checks
                .values()
                .filter(|check| check.pending.is_some())
                .count(),
        );
        for job in records.iter().rev() {
            if slots == 0 {
                break;
            }
            let snapshot = job.snapshot();
            if snapshot.target != target || snapshot.state != JobState::Unknown {
                continue;
            }
            let check = self.checks.entry(snapshot.id).or_default();
            if check.epoch != self.epoch && check.pending.is_none() {
                start_check(ui, engine, snapshot.details.probe, check, self.epoch);
                slots -= 1;
            }
        }
    }

    pub fn active_count(&self, queue: &JobQueue) -> usize {
        queue
            .records()
            .iter()
            .filter(|job| active(job.snapshot().state))
            .count()
    }

    pub fn render(&mut self, ui: &mut Ui, queue: &JobQueue, connected: Option<&Engine>) {
        page::resource_panes(ui, 0.55, |ui, pane, height| match pane {
            page::Pane::List => self.list(ui, queue, height),
            page::Pane::Detail => self.details(ui, queue, connected, height),
        });
    }

    fn list(&mut self, ui: &mut Ui, queue: &JobQueue, height: f32) {
        panel(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Search jobs")
                        .desired_width(140.0),
                );
                for (filter, label) in [
                    (Filter::All, "All"),
                    (Filter::Active, "Active"),
                    (Filter::Succeeded, "Succeeded"),
                    (Filter::Failed, "Failed"),
                    (Filter::Unknown, "Unknown"),
                ] {
                    ui.selectable_value(&mut self.filter, filter, label);
                }
            });
            let p = page::theme(ui);
            let width = (ui.available_width() - 34.0).max(120.0);
            let show_started = width >= 345.0;
            let status_width = if width >= 280.0 { 115.0 } else { 90.0 };
            let time_width = if show_started { width * 0.27 } else { 0.0 };
            let operation_width = (width - status_width - time_width).max(50.0);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                cell(ui, "OPERATION", operation_width, p.text_muted);
                cell(ui, "STATUS", status_width, p.text_muted);
                if show_started {
                    cell(ui, "STARTED", time_width, p.text_muted);
                }
            });
            let query = self.search.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .id_salt("docker-jobs-list")
                .max_height((height - 88.0).max(55.0))
                .show(ui, |ui| {
                    let mut index = 0;
                    for job in queue.records().iter().rev() {
                        let snapshot = job.snapshot();
                        let target = snapshot.target.label();
                        if !self.filter.matches(snapshot.state)
                            || !(snapshot.details.label.to_lowercase().contains(&query)
                                || target.to_lowercase().contains(&query))
                        {
                            continue;
                        }
                        let selected = self.selected == Some(snapshot.id);
                        let fill = if selected {
                            page::theme(ui).bg_card_active
                        } else if index % 2 == 0 {
                            page::theme(ui).bg_subtle
                        } else {
                            page::theme(ui).bg_card
                        };
                        index += 1;
                        ui.push_id(snapshot.id, |ui| {
                            egui::Frame::none()
                                .fill(fill)
                                .rounding(7.0)
                                .inner_margin(6.0)
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        let title = egui::Label::new(
                                            RichText::new(&snapshot.details.label).strong(),
                                        )
                                        .sense(egui::Sense::click())
                                        .truncate();
                                        if ui
                                            .add_sized([operation_width, 22.0], title)
                                            .on_hover_text(&snapshot.details.label)
                                            .clicked()
                                        {
                                            self.selected = Some(snapshot.id);
                                        }
                                        let (label, color) = state_badge(ui, snapshot.state);
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(status_width, 22.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                chip(ui, label, color);
                                            },
                                        );
                                        if show_started {
                                            cell(
                                                ui,
                                                &stamp(
                                                    snapshot
                                                        .started_at
                                                        .or(Some(snapshot.queued_at)),
                                                ),
                                                time_width,
                                                p.text_muted,
                                            );
                                        }
                                    });
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(target).color(page::theme(ui).text_muted),
                                        )
                                        .truncate(),
                                    );
                                });
                        });
                    }
                    if index == 0 {
                        ui.label(if queue.records().is_empty() {
                            "No jobs yet."
                        } else {
                            "No jobs match these filters."
                        });
                    }
                });
        });
    }

    fn details(&mut self, ui: &mut Ui, queue: &JobQueue, connected: Option<&Engine>, height: f32) {
        panel(ui, |ui| {
            let id = self.selected;
            let job = queue
                .records()
                .iter()
                .find(|job| Some(job.snapshot().id) == id)
                .or_else(|| {
                    if id.is_none() {
                        queue.records().back()
                    } else {
                        None
                    }
                });
            let Some(job) = job else {
                self.selected = None;
                ui.label("Select a job to see its details.");
                return;
            };
            let snapshot = job.snapshot();
            ui.label(
                RichText::new(&snapshot.details.label)
                    .text_style(egui::TextStyle::Heading)
                    .strong()
                    .color(page::theme(ui).text_primary),
            );
            ui.horizontal_wrapped(|ui| {
                let (label, color) = state_badge(ui, snapshot.state);
                chip(ui, label, color);
                if active(snapshot.state) {
                    let requested = job.cancel_requested();
                    if ui
                        .add_enabled(
                            !requested,
                            egui::Button::new(if requested {
                                "Cancel requested"
                            } else {
                                "Cancel job"
                            }),
                        )
                        .clicked()
                    {
                        job.cancel();
                    }
                }
            });
            if active(snapshot.state) {
                let (stage, _) = job.activity();
                let text = if snapshot.state == JobState::Queued {
                    "Waiting in the engine queue".to_owned()
                } else {
                    job.build_progress().unwrap_or_else(|| {
                        if stage.is_empty() {
                            "Starting".into()
                        } else {
                            stage.into()
                        }
                    })
                };
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(text);
                });
            }
            egui::ScrollArea::vertical()
                .id_salt("docker-job-details")
                .max_height((height - 85.0).max(52.0))
                .show(ui, |ui| {
                    tile(ui, "Target", &snapshot.target.label());
                    ui.horizontal_wrapped(|ui| {
                        tile(ui, "Queued", &stamp(Some(snapshot.queued_at)));
                        tile(ui, "Started", &stamp(snapshot.started_at));
                        tile(ui, "Finished", &stamp(snapshot.finished_at));
                        tile(ui, "Elapsed", &elapsed(&snapshot));
                    });
                    if snapshot.state == JobState::Unknown {
                        self.unknown(ui, connected, &snapshot);
                    }
                    let (_, live) = job.activity();
                    let build = job.build_output();
                    let text = if !snapshot.output.trim().is_empty() {
                        snapshot.output.as_ref()
                    } else if !live.trim().is_empty() {
                        live.as_ref()
                    } else {
                        build.as_deref().unwrap_or("")
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Output").strong().color(page::theme(ui).text_primary));
                        if ui
                            .add_enabled(!text.trim().is_empty(), egui::Button::new("Copy"))
                            .clicked()
                        {
                            ui.ctx().copy_text(text.to_owned());
                        }
                    });
                    if text.trim().is_empty() {
                        ui.label(RichText::new("No job output to show.").color(page::theme(ui).text_muted));
                    } else {
                        ui.add(
                            egui::Label::new(RichText::new(text).monospace().color(page::theme(ui).text_primary))
                                .selectable(true),
                        );
                    }
                });
        });
    }

    fn unknown(&mut self, ui: &mut Ui, connected: Option<&Engine>, snapshot: &JobSnapshot) {
        let check = self.checks.entry(snapshot.id).or_default();
        ui.colored_label(
            page::theme(ui).warning,
            "The engine did not confirm this job’s outcome.",
        );
        if check.pending.is_some() {
            ui.label("Checking the current engine state…");
        }
        if let Some((at, result)) = &check.result {
            ui.label(
                RichText::new(format!("Checked {} · {result}", stamp(Some(*at))))
                    .color(page::theme(ui).text_muted),
            );
        }
        let engine = connected.filter(|engine| engine.job_target() == snapshot.target);
        if ui
            .add_enabled(
                engine.is_some() && check.pending.is_none(),
                egui::Button::new("Recheck engine state"),
            )
            .on_disabled_hover_text("Connect to this job’s engine to check its current state.")
            .clicked()
        {
            if let Some(engine) = engine {
                start_check(
                    ui,
                    engine,
                    snapshot.details.probe.clone(),
                    check,
                    self.epoch,
                );
            }
        }
    }
}

fn start_check(ui: &Ui, engine: &Engine, probe: Probe, check: &mut Check, epoch: u64) {
    check.epoch = epoch;
    check.pending = Some(spawn(ui, engine, move |engine| {
        observe(&probe, |operation, args| engine.read(operation, args))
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

fn unavailable() -> String {
    "The current engine state could not be verified.".into()
}

fn observe(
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
            super::images::validate_id(&image).map_err(|_| unavailable())?;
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
        Probe::Compose(project) if !project.is_empty() => {
            let filter = format!("label=com.docker.compose.project={project}");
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
            let running = rows.iter().filter(|row| row.state == "running").count();
            Ok(format!(
                "Current project inventory: {running} running of {} containers.",
                rows.len()
            ))
        }
        _ => {
            read("info", &["--format", "{{.ServerVersion}}"]).map_err(|_| unavailable())?;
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

fn active(state: JobState) -> bool {
    matches!(state, JobState::Queued | JobState::Running)
}

fn state_badge(ui: &Ui, state: JobState) -> (&'static str, egui::Color32) {
    match state {
        JobState::Queued => ("Queued", page::theme(ui).text_muted),
        JobState::Running => ("Running", page::theme(ui).info),
        JobState::Succeeded => ("Succeeded", page::theme(ui).success),
        JobState::Failed => ("Failed", page::theme(ui).danger),
        JobState::Canceled => ("Canceled", page::theme(ui).text_muted),
        JobState::Unknown => ("Unknown", page::theme(ui).warning),
    }
}

fn stamp(time: Option<SystemTime>) -> String {
    time.map(|time| {
        let time: chrono::DateTime<chrono::Local> = time.into();
        time.format("%b %d, %H:%M:%S").to_string()
    })
    .unwrap_or_else(|| "—".into())
}

fn elapsed(snapshot: &JobSnapshot) -> String {
    let Some(start) = snapshot.started_at else {
        return "—".into();
    };
    let finish = snapshot.finished_at.unwrap_or_else(SystemTime::now);
    let seconds = finish.duration_since(start).unwrap_or_default().as_secs();
    if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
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
            ui.label(RichText::new(label).color(page::theme(ui).text_muted));
            ui.label(RichText::new(value).color(page::theme(ui).text_primary));
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconciliation_uses_exact_read_only_volume_inventory() {
        let presence = observe(&Probe::Volume("data".into()), |operation, args| {
            assert_eq!(operation, "volume");
            assert_eq!(
                args,
                ["ls", "--filter", "name=data", "--format", "{{json .Name}}"]
            );
            Ok("\"data-backup\"\n".into())
        })
        .unwrap();
        assert_eq!(presence, "Volume is absent.");
    }

    #[test]
    fn a_failed_inventory_is_not_reported_as_absence() {
        assert_eq!(
            observe(&Probe::NetworkName("app".into()), |_, _| Err(
                "broken SSH".into()
            )),
            Err(unavailable())
        );
    }

    #[test]
    fn reconciliation_checks_id_shaped_network_names_by_name() {
        let name = "a".repeat(64);
        let result = observe(&Probe::NetworkName(name.clone()), |operation, args| {
            assert_eq!(operation, "network");
            assert!(args.contains(&"{{json .Name}}"));
            assert!(args.contains(&format!("name={name}").as_str()));
            Ok(serde_json::to_string(&name).unwrap())
        });
        assert_eq!(result.as_deref(), Ok("Network is present."));
    }
}
