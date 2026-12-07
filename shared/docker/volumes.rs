use super::{
    containers::{cell, chip, poll, spawn, ALTERNATE, SELECTED, TILE},
    jobs::{Job, JobEngine, JobQueue, JobState, JobTarget, Preflight},
    page, parse_json_lines, Engine,
};
use egui::{RichText, Ui};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Volume {
    name: String,
    driver: String,
}

#[derive(Clone, Deserialize, Eq, PartialEq)]
struct Details {
    name: String,
    driver: String,
    scope: Option<String>,
    created: Option<String>,
    mountpoint: Option<String>,
    compose: Option<String>,
    size: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Mount {
    #[serde(rename = "Type")]
    kind: String,
    name: Option<String>,
    destination: String,
    #[serde(rename = "RW")]
    writable: bool,
}

#[derive(Deserialize)]
struct Container {
    id: String,
    name: String,
    state: String,
    mounts: Option<Vec<Mount>>,
}

#[derive(Clone)]
struct Attachment {
    id: String,
    name: String,
    state: String,
    destination: String,
    writable: bool,
}

type AttachmentIndex = HashMap<String, Vec<Attachment>>;

struct Inventory {
    rows: Vec<Volume>,
    attachments: Result<AttachmentIndex, String>,
}

struct Inspection {
    volume: Details,
    attachments: Vec<Attachment>,
}

fn read_inventory(engine: Engine) -> Result<Inventory, String> {
    let output = engine.read("volume", &["ls", "--format", "{{json .}}"])?;
    let rows = parse_json_lines(&output)?
        .into_iter()
        .map(|json| {
            serde_json::from_value(json)
                .map_err(|_| "Docker returned an unreadable volume.".to_owned())
        })
        .collect::<Result<Vec<Volume>, String>>()?;
    let attachments = if rows.is_empty() {
        Ok(HashMap::new())
    } else {
        read_attachments(&engine, None)
    };
    Ok(Inventory { rows, attachments })
}

fn read_attachments(engine: &Engine, volume: Option<&str>) -> Result<AttachmentIndex, String> {
    let filter = volume.map(|name| format!("volume={name}"));
    let mut args = vec!["--all", "--no-trunc", "--format", "{{json .ID}}"];
    if let Some(filter) = &filter {
        args.extend(["--filter", filter]);
    }
    let ids = parse_json_lines(
        &engine
            .read("ps", &args)
            .map_err(|error| format!("Could not verify volume attachments: {error}"))?,
    )?;
    let mut index = HashMap::new();
    for batch in ids.chunks(64) {
        let format = r#"{"id":{{json .Id}},"name":{{json .Name}},"state":{{json .State.Status}},"mounts":{{json .Mounts}}}"#;
        let mut args = vec!["inspect", "--format", format, "--"];
        for id in batch {
            args.push(
                id.as_str()
                    .filter(|id| super::valid_container_id(id))
                    .ok_or(
                    "Docker returned an invalid container ID while checking volume attachments.",
                )?,
            );
        }
        let output = engine
            .read("container", &args)
            .map_err(|error| format!("Could not inspect volume attachments: {error}"))?;
        let rows = parse_json_lines(&output)?;
        if rows.len() != batch.len() {
            return Err("Container inventory changed while checking volume attachments. Refresh and try again.".into());
        }
        let mut checked = std::collections::HashSet::new();
        for row in rows {
            let container: Container = serde_json::from_value(row)
                .map_err(|_| "Docker returned an unreadable mount list.".to_owned())?;
            if !super::valid_container_id(&container.id)
                || !batch
                    .iter()
                    .any(|id| id.as_str() == Some(container.id.as_str()))
                || !checked.insert(container.id.clone())
            {
                return Err(
                    "Docker returned an invalid container ID while inspecting attachments.".into(),
                );
            }
            add_attachments(&mut index, container)?;
        }
    }
    Ok(index)
}

fn add_attachments(index: &mut AttachmentIndex, container: Container) -> Result<(), String> {
    for mount in container.mounts.into_iter().flatten() {
        if mount.kind != "volume" {
            continue;
        }
        let name = mount
            .name
            .filter(|name| !name.is_empty())
            .ok_or("Docker returned a volume attachment without a name.")?;
        index.entry(name).or_default().push(Attachment {
            id: container.id.clone(),
            name: container.name.trim_start_matches('/').into(),
            state: container.state.clone(),
            destination: mount.destination,
            writable: mount.writable,
        });
    }
    Ok(())
}

fn inspect_details(engine: &Engine, name: &str) -> Result<Details, String> {
    if !valid_name(name) {
        return Err("Enter a valid Docker volume name.".into());
    }
    let format = r#"{"name":{{json .Name}},"driver":{{json .Driver}},"scope":{{json .Scope}},"created":{{json .CreatedAt}},"mountpoint":{{json .Mountpoint}},"compose":{{if .Labels}}{{json (index .Labels "com.docker.compose.project")}}{{else}}null{{end}},"size":{{if .UsageData}}{{json .UsageData.Size}}{{else}}null{{end}}}"#;
    let output = engine.read("volume", &["inspect", "--format", format, "--", name])?;
    let details: Details = serde_json::from_str(&output)
        .map_err(|_| "Docker returned unreadable volume details.".to_owned())?;
    if details.name != name {
        return Err("Docker returned details for a different volume.".into());
    }
    Ok(details)
}

fn inspect(engine: Engine, name: &str) -> Result<Inspection, String> {
    let volume = inspect_details(&engine, name)?;
    let attachments = read_attachments(&engine, Some(name))?
        .remove(name)
        .unwrap_or_default();
    Ok(Inspection {
        volume,
        attachments,
    })
}

fn valid_name(name: &str) -> bool {
    name.len() >= 2
        && name.len() <= 255
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

fn attachment_names(attachments: &[Attachment]) -> String {
    let mut names = attachments
        .iter()
        .map(|entry| entry.name.as_str())
        .collect::<Vec<_>>();
    names.sort_unstable();
    names.dedup();
    names.join(", ")
}

#[derive(Default, PartialEq)]
enum Filter {
    #[default]
    All,
    InUse,
    Unused,
}

enum Form {
    Create(String),
    Remove(Details),
}

struct Record {
    job: Job,
    prior: JobState,
}

#[derive(Default)]
pub struct Volumes {
    target: Option<JobTarget>,
    current: Option<Inventory>,
    pending: Option<Receiver<Result<Inventory, String>>>,
    list_error: Option<String>,
    revision: u64,
    refreshed: Option<Instant>,
    search: String,
    filter: Filter,
    selected: Option<String>,
    inspected: Option<Result<Inspection, String>>,
    inspecting: Option<Receiver<Result<Inspection, String>>>,
    form: Option<Form>,
    form_error: Option<String>,
    records: Vec<Record>,
}

impl Volumes {
    pub fn count(&self, engine: &Engine) -> Option<usize> {
        if self.target.as_ref() != Some(&engine.job_target()) {
            return None;
        }
        self.current.as_ref().map(|inventory| inventory.rows.len())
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
        self.form = Some(Form::Create(String::new()));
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
        let mut changed = false;
        let mut busy = false;
        let mut latest = None;
        for record in &mut self.records {
            let job = record.job.snapshot();
            if job.target != target {
                continue;
            }
            if matches!(job.state, JobState::Queued | JobState::Running) {
                busy = true;
                ui.ctx().request_repaint_after(Duration::from_millis(250));
            } else if job.state != record.prior {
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
                JobState::Unknown => "Outcome unknown. Refresh before retrying.",
            };
            ui.label(format!("Volume {} · {state}", job.operation));
            if job.state == JobState::Failed {
                ui.colored_label(page::DANGER, if job.output.trim().is_empty() {
                    "Docker refused the volume operation. Refresh and check the volume and its attachments."
                } else { job.output.trim() });
            }
        }
        if let Some(result) = poll(&mut self.pending) {
            match result {
                Ok(inventory) => {
                    if let Some(name) = self.selected.clone() {
                        if inventory.rows.iter().any(|row| row.name == name) {
                            if self.inspecting.is_none() {
                                self.select(ui, engine, name);
                            }
                        } else {
                            self.selected = None;
                            self.inspected = None;
                            self.inspecting = None;
                            if matches!(self.form, Some(Form::Remove(_))) {
                                self.close_form();
                            }
                        }
                    }
                    self.current = Some(inventory);
                    self.list_error = None;
                }
                Err(error) => self.list_error = Some(error),
            }
        }
        if let Some(result) = poll(&mut self.inspecting) {
            self.inspected = Some(result);
        }
        if self.pending.is_none() && (self.refreshed.is_none() || self.revision != revision) {
            let wait = self.refreshed.map_or(Duration::ZERO, |last| {
                Duration::from_secs(2).saturating_sub(last.elapsed())
            });
            if wait.is_zero() {
                self.refreshed = Some(Instant::now());
                self.revision = revision;
                self.pending = Some(spawn(ui, engine, read_inventory));
            } else {
                ui.ctx().request_repaint_after(wait);
            }
        }

        let height = ui.available_height().max(140.0);
        let (selection, focus) = if ui.available_width() >= 800.0 {
            let width = ui.available_width() * 0.52;
            ui.horizontal_top(|ui| {
                let selection = ui
                    .vertical(|ui| {
                        ui.set_min_width(width);
                        ui.set_max_width(width);
                        self.list(ui, height)
                    })
                    .inner;
                let focus = ui
                    .vertical(|ui| self.details(ui, engine, engine_name, height, stale || busy))
                    .inner;
                (selection, focus)
            })
            .inner
        } else {
            let selection = self.list(ui, height * 0.48);
            let focus = self.details(ui, engine, engine_name, height * 0.52, stale || busy);
            (selection, focus)
        };
        if let Some(name) = selection {
            self.close_form();
            self.select(ui, engine, name);
        }
        self.confirm(ui, engine, engine_name, queue, stale || busy);
        focus
    }

    fn select(&mut self, ui: &Ui, engine: &Engine, name: String) {
        if self.selected.as_deref() != Some(&name) {
            self.inspected = None;
        }
        self.selected = Some(name.clone());
        self.inspecting = Some(spawn(ui, engine, move |engine| inspect(engine, &name)));
    }

    fn list(&mut self, ui: &mut Ui, height: f32) -> Option<String> {
        let mut chosen = None;
        panel(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Search volumes")
                        .desired_width(145.0),
                );
                ui.selectable_value(&mut self.filter, Filter::All, "All");
                ui.selectable_value(&mut self.filter, Filter::InUse, "In use");
                ui.selectable_value(&mut self.filter, Filter::Unused, "Unused");
            });
            if let Some(error) = &self.list_error {
                ui.colored_label(page::DANGER, error);
            }
            let Some(inventory) = &self.current else {
                if self.pending.is_some() {
                    ui.spinner();
                }
                return;
            };
            if let Err(error) = &inventory.attachments {
                ui.colored_label(page::WARNING, error);
            }
            if inventory.rows.is_empty() {
                ui.label("No volumes on this engine.");
                return;
            }
            let name_width = (ui.available_width() * 0.36).min(170.0);
            let driver_width = (ui.available_width() * 0.18).min(90.0);
            ui.horizontal_wrapped(|ui| {
                cell(ui, "VOLUME", name_width, page::MUTED);
                cell(ui, "DRIVER", driver_width, page::MUTED);
                ui.label(RichText::new("USED BY").color(page::MUTED));
            });
            let search = self.search.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .id_salt("docker-volume-list")
                .max_height((height - 90.0).max(60.0))
                .show(ui, |ui| {
                    let mut visible = 0;
                    for row in &inventory.rows {
                        let attached = inventory
                            .attachments
                            .as_ref()
                            .ok()
                            .map(|index| index.get(&row.name).map_or(&[][..], Vec::as_slice));
                        if (self.filter == Filter::InUse
                            && !attached.is_some_and(|items| !items.is_empty()))
                            || (self.filter == Filter::Unused
                                && !attached.is_some_and(<[_]>::is_empty))
                            || !row.name.to_lowercase().contains(&search)
                        {
                            continue;
                        }
                        let selected = self.selected.as_deref() == Some(&row.name);
                        let color = if selected {
                            SELECTED
                        } else if visible % 2 == 0 {
                            ALTERNATE
                        } else {
                            page::PANEL
                        };
                        visible += 1;
                        ui.push_id(&row.name, |ui| {
                            egui::Frame::none()
                                .fill(color)
                                .rounding(6.0)
                                .inner_margin(5.0)
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        let label = egui::Label::new(
                                            RichText::new(&row.name).strong().color(page::TEXT),
                                        )
                                        .truncate()
                                        .sense(egui::Sense::click());
                                        if ui
                                            .add_sized([name_width, 22.0], label)
                                            .on_hover_text(&row.name)
                                            .clicked()
                                        {
                                            chosen = Some(row.name.clone());
                                        }
                                        cell(ui, &row.driver, driver_width, page::TEXT);
                                        match attached {
                                            Some([]) => chip(ui, "Unused", page::MUTED),
                                            Some(items) => {
                                                let names = attachment_names(items);
                                                let width = ui.available_width().max(50.0);
                                                cell(ui, &names, width, page::ONLINE);
                                            }
                                            None => chip(ui, "Unknown", page::WARNING),
                                        }
                                    });
                                });
                        });
                    }
                    if visible == 0 {
                        ui.label("No volumes match these filters.");
                    }
                });
        });
        chosen
    }

    fn details(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        engine_name: &str,
        height: f32,
        blocked: bool,
    ) -> Option<String> {
        let mut focus = None;
        panel(ui, |ui| {
            let Some(name) = self.selected.clone() else {
                ui.label("Select a volume to inspect it.");
                return;
            };
            ui.label(RichText::new(&name).size(19.0).strong().color(page::TEXT));
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(self.inspecting.is_none(), egui::Button::new("Inspect"))
                    .on_disabled_hover_text("Volume inspection is running.")
                    .clicked()
                {
                    self.select(ui, engine, name.clone());
                }
                let verified = self
                    .inspected
                    .as_ref()
                    .and_then(|result| result.as_ref().ok());
                let reason = if blocked {
                    Some("Wait for the engine connection and any volume job to finish.")
                } else if self.inspecting.is_some()
                    || self.list_error.is_some()
                    || verified.is_none()
                {
                    Some("Verify volume details and attachments before removing it.")
                } else if verified.is_some_and(|inspection| !inspection.attachments.is_empty()) {
                    Some("Attached containers must be removed before the volume can be removed.")
                } else {
                    None
                };
                if ui
                    .add_enabled(
                        reason.is_none(),
                        egui::Button::new("Remove").fill(egui::Color32::from_rgb(58, 31, 42)),
                    )
                    .on_disabled_hover_text(reason.unwrap_or_default())
                    .clicked()
                {
                    if let Some(inspection) = verified {
                        self.form = Some(Form::Remove(inspection.volume.clone()));
                        self.form_error = None;
                    }
                }
            });
            egui::ScrollArea::vertical()
                .id_salt("docker-volume-details")
                .max_height((height - 80.0).max(55.0))
                .show(ui, |ui| match &self.inspected {
                    Some(Ok(inspection)) => {
                        let volume = &inspection.volume;
                        let size = volume
                            .size
                            .and_then(|size| u64::try_from(size).ok())
                            .map(crate::apps::actions::format_bytes);
                        for (label, value) in [
                            ("Driver", Some(volume.driver.as_str())),
                            ("Scope", volume.scope.as_deref()),
                            ("Size", size.as_deref()),
                            ("Created", volume.created.as_deref()),
                            ("Compose project", volume.compose.as_deref()),
                        ] {
                            if label != "Compose project" || value.is_some() {
                                tile(
                                    ui,
                                    label,
                                    value
                                        .filter(|value| !value.is_empty())
                                        .unwrap_or("Unavailable"),
                                );
                            }
                        }
                        tile(
                            ui,
                            &format!("Mountpoint on {engine_name}"),
                            volume
                                .mountpoint
                                .as_deref()
                                .filter(|value| !value.is_empty())
                                .unwrap_or("Unavailable"),
                        );
                        ui.label(
                            RichText::new("Attached containers")
                                .strong()
                                .color(page::TEXT),
                        );
                        if inspection.attachments.is_empty() {
                            ui.label(RichText::new("No attached containers.").color(page::MUTED));
                        } else {
                            egui::Frame::none()
                                .fill(page::WARNING.gamma_multiply(0.15))
                                .rounding(8.0)
                                .inner_margin(8.0)
                                .show(ui, |ui| {
                                    ui.colored_label(
                                        page::WARNING,
                                        format!(
                                            "Removal is blocked while attached to {}.",
                                            attachment_names(&inspection.attachments)
                                        ),
                                    );
                                    ui.label(
                                        "Remove the attached containers first, or keep the volume.",
                                    );
                                });
                            for entry in &inspection.attachments {
                                ui.push_id((&entry.id, &entry.destination), |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(&entry.name).strong().color(page::TEXT),
                                        );
                                        chip(
                                            ui,
                                            &entry.state,
                                            if entry.state == "running" {
                                                page::ONLINE
                                            } else {
                                                page::MUTED
                                            },
                                        );
                                        if ui.button("View container").clicked() {
                                            focus = Some(entry.id.clone());
                                        }
                                    });
                                    let mode = if entry.writable {
                                        "read-write"
                                    } else {
                                        "read-only"
                                    };
                                    ui.label(
                                        RichText::new(format!("{} · {mode}", entry.destination))
                                            .color(page::MUTED),
                                    );
                                });
                            }
                        }
                    }
                    Some(Err(error)) => {
                        ui.colored_label(page::DANGER, error);
                    }
                    None => {
                        ui.spinner();
                    }
                });
        });
        focus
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
        let title = if matches!(form, Form::Create(_)) {
            "Create Volume"
        } else {
            "Remove Volume"
        };
        let mut close = false;
        let mut submitted = None;
        egui::Window::new(title)
            .id(egui::Id::new("docker-volume-confirm"))
            .collapsible(false)
            .show(ui.ctx(), |ui| {
                ui.label(engine_name);
                match form {
                    Form::Create(name) => {
                        ui.label("Name");
                        ui.add(
                            egui::TextEdit::singleline(name)
                                .hint_text("application-data")
                                .char_limit(255),
                        );
                        ui.label("Driver: local");
                    }
                    Form::Remove(volume) => {
                        ui.label(RichText::new(&volume.name).strong());
                        ui.colored_label(
                            page::WARNING,
                            "Removing this volume permanently deletes its data.",
                        );
                        ui.label("Docker will recheck that no containers are attached.");
                    }
                }
                if let Some(error) = &self.form_error {
                    ui.colored_label(page::DANGER, error);
                }
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                    if ui
                        .add_enabled(!blocked, egui::Button::new(title))
                        .on_disabled_hover_text(
                            "Wait for the engine connection and any volume job to finish.",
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

fn submit(engine: &Engine, queue: &mut JobQueue, form: &Form) -> Result<Job, String> {
    let target = engine.clone();
    let preflight: Preflight;
    let arguments = match form {
        Form::Create(name) => {
            let name = name.trim();
            if !valid_name(name) {
                return Err("Use at least two letters, numbers, dots, underscores, or hyphens. Start with a letter or number.".into());
            }
            let expected = name.to_owned();
            preflight = Box::new(move || {
                let filter = format!("name={expected}");
                let output = target.read(
                    "volume",
                    &["ls", "--filter", &filter, "--format", "{{json .Name}}"],
                )?;
                if parse_json_lines(&output)?
                    .iter()
                    .any(|value| value.as_str() == Some(&expected))
                {
                    return Err(
                        "A volume with this exact name already exists on the selected engine."
                            .into(),
                    );
                }
                Ok(())
            });
            vec!["create", "--driver", "local", "--", name]
        }
        Form::Remove(volume) => {
            let expected = volume.clone();
            preflight = Box::new(move || {
                let current = inspect(target, &expected.name)?;
                if !same_identity(&current.volume, &expected) {
                    return Err("This volume changed. Inspect it again before removing it.".into());
                }
                if !current.attachments.is_empty() {
                    return Err(format!(
                        "Removal blocked: the volume is attached to {}.",
                        attachment_names(&current.attachments)
                    ));
                }
                Ok(())
            });
            vec!["rm", "--", &volume.name]
        }
    };
    let engine = match engine {
        Engine::Local(target) => JobEngine::Local(target),
        Engine::Remote(engine) => JobEngine::Ssh(engine),
    };
    queue
        .submit_checked(
            engine,
            "volume",
            &arguments,
            Duration::from_secs(90),
            super::jobs::JobOutput::Hidden,
            Some(preflight),
        )
        .map_err(|error| error.to_string())
}

fn same_identity(current: &Details, expected: &Details) -> bool {
    current.name == expected.name
        && current.created == expected.created
        && current.driver == expected.driver
        && current.scope == expected.scope
        && current.mountpoint == expected.mountpoint
        && current.compose == expected.compose
}

fn panel(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    egui::Frame::none()
        .fill(page::PANEL)
        .rounding(12.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}

fn tile(ui: &mut Ui, label: &str, value: &str) {
    egui::Frame::none()
        .fill(TILE)
        .rounding(7.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(label).color(page::MUTED));
            ui.label(RichText::new(value).color(page::TEXT));
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopped_container_mounts_count_and_bind_mounts_do_not() {
        let container: Container = serde_json::from_value(serde_json::json!({
            "id": "a".repeat(64),
            "name": "/db",
            "state": "exited",
            "mounts": [
                {"Type":"volume","Name":"pgdata","Destination":"/data","RW":true},
                {"Type":"bind","Name":"","Destination":"/other","RW":false}
            ]
        }))
        .unwrap();
        let mut index = HashMap::new();
        add_attachments(&mut index, container).unwrap();
        assert_eq!(index.len(), 1);
        assert_eq!(attachment_names(&index["pgdata"]), "db");
        assert_eq!(index["pgdata"][0].state, "exited");
    }

    #[test]
    fn volume_name_is_an_explicit_operand() {
        assert!(valid_name("pgdata_1"));
        assert!(!valid_name("--force"));
        assert!(!valid_name("/path/to/data"));
    }

    #[test]
    fn a_recreated_volume_is_not_the_prior_volume() {
        let first: Details = serde_json::from_value(serde_json::json!({
            "name": "pgdata", "driver": "local", "created": "first", "size": 12
        }))
        .unwrap();
        let mut other = first.clone();
        other.size = Some(13);
        assert!(same_identity(&first, &other));
        other.created = Some("later".into());
        assert!(!same_identity(&first, &other));
    }
}
