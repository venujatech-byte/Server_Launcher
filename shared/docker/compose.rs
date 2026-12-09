use super::{
    containers::{chip, poll, spawn},
    image_actions::valid_reference,
    jobs::JobTarget,
    page, parse_json_lines, DockerCommand, Engine,
};
use egui::{RichText, Ui};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::IpAddr,
    path::Path,
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};

const COMPOSE_ENV: &[&str] = &[
    "COMPOSE_FILE",
    "COMPOSE_PROJECT_NAME",
    "COMPOSE_PROFILES",
    "COMPOSE_ENV_FILES",
    "COMPOSE_PATH_SEPARATOR",
    "COMPOSE_IGNORE_ORPHANS",
    "COMPOSE_REMOVE_ORPHANS",
];
const CONFIG_LIMIT: u64 = 1024 * 1024;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct Project {
    pub(super) name: String,
    pub(super) directory: String,
    pub(super) files: Vec<String>,
}

impl Project {
    pub(super) fn validate(&self, engine: &Engine) -> Result<(), String> {
        if !valid_name(&self.name, false) {
            return Err("Use a lowercase Compose project name with letters, digits, hyphens or underscores.".into());
        }
        if !absolute(engine, &self.directory)
            || self.files.is_empty()
            || self.files.iter().any(|file| !absolute(engine, file))
        {
            return Err("Enter an absolute project directory and at least one absolute Compose file path on this engine’s machine.".into());
        }
        Ok(())
    }

    pub(super) fn docker(&self, engine: &Engine, operation: &str) -> DockerCommand {
        let mut command = DockerCommand::new(engine.target(), "compose").args([
            "--project-directory",
            &self.directory,
            "-p",
            &self.name,
        ]);
        for file in &self.files {
            command = command.args(["-f", file.as_str()]);
        }
        command.arg(operation)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ConfigFiles {
    String(String),
    Files(Vec<String>),
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Listed {
    name: String,
    status: String,
    config_files: ConfigFiles,
}

struct ProjectRow {
    project: Project,
    status: String,
    running: bool,
}

enum Inventory {
    Available(Vec<ProjectRow>),
    PluginUnavailable,
}

fn list(engine: Engine) -> Result<Inventory, String> {
    let output = capture(
        compose_query(
            &engine,
            DockerCommand::new(engine.target(), "compose")
                .args(["ls", "--all", "--format", "json"]),
        ),
        "Could not list Compose projects on the selected engine. Verify engine access and refresh.",
    );
    if output.is_err() && capture(
        compose_query(
            &engine,
            DockerCommand::new(engine.target(), "compose").arg("version"),
        ),
        "Could not check Docker Compose.",
    )
    .is_err()
    {
        return Ok(Inventory::PluginUnavailable);
    }
    let output = output?;
    let rows: Vec<Listed> = rows(&output)?;
    let projects = rows
        .into_iter()
        .filter_map(|row| {
            let files: Vec<String> = match row.config_files {
                ConfigFiles::String(raw) => raw
                    .split(',')
                    .map(str::trim)
                    .filter(|path| !path.is_empty())
                    .map(str::to_owned)
                    .collect(),
                ConfigFiles::Files(paths) => paths,
            };
            let first = files.first()?;
            let directory = parent(&engine, first)?;
            let project = Project {
                name: row.name,
                directory,
                files,
            };
            if project.validate(&engine).is_err() {
                return None;
            }
            let running = row
                .status
                .split(',')
                .any(|status| status.trim_start().starts_with("running"));
            let status = if row
                .status
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || " (),_-".contains(ch))
            {
                row.status
            } else {
                "Unavailable".into()
            };
            Some(ProjectRow {
                project,
                status,
                running,
            })
        })
        .collect();
    Ok(Inventory::Available(projects))
}

fn rows<T: serde::de::DeserializeOwned>(text: &str) -> Result<Vec<T>, String> {
    if text.trim_start().starts_with('[') {
        return serde_json::from_str(text)
            .map_err(|_| "Docker Compose returned an unreadable list.".into());
    }
    parse_json_lines(text)
        .map_err(|_| "Docker Compose returned an unreadable list.".to_owned())?
        .into_iter()
        .map(|item| {
            serde_json::from_value(item)
                .map_err(|_| "Docker Compose returned an unreadable list entry.".to_owned())
        })
        .collect()
}

pub(super) fn compose_command(engine: &Engine, docker: DockerCommand) -> Command {
    compose_transport(engine, docker, super::remote_binary_command)
}

fn compose_query(engine: &Engine, docker: DockerCommand) -> Command {
    compose_transport(engine, docker, super::remote_query_command)
}

fn compose_transport(
    engine: &Engine,
    docker: DockerCommand,
    ssh_command: fn(&super::SshEngine, &str) -> Command,
) -> Command {
    match engine {
        Engine::Local(_) => {
            let mut command = engine.command(docker);
            for name in COMPOSE_ENV {
                command.env_remove(name);
            }
            command
        }
        Engine::Remote(ssh) => {
            let script = format!(
                "unset {}; {}",
                COMPOSE_ENV.join(" "),
                super::remote_docker_command(&docker)
            );
            ssh_command(ssh, &script)
        }
    }
}

// Compose errors can contain interpolated values, so discard stderr and hold bounded stdout in memory.
pub(super) fn capture(mut command: Command, failure: &str) -> Result<String, String> {
    command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().map_err(|_| failure.to_owned())?;
    let stdout = child.stdout.take().expect("stdout is piped");
    let (tx, rx) = mpsc::channel();
    if std::thread::Builder::new()
        .name("compose-output".into())
        .spawn(move || {
            let mut bytes = Vec::new();
            let result = stdout
                .take(CONFIG_LIMIT + 1)
                .read_to_end(&mut bytes)
                .map(|_| bytes);
            let _ = tx.send(result);
        })
        .is_err()
    {
        super::stop_stream(&mut child);
        return Err(failure.into());
    }
    let start = Instant::now();
    let mut output = None;
    let status = loop {
        if output.is_none() {
            match rx.try_recv() {
                Ok(Ok(bytes)) if bytes.len() as u64 <= CONFIG_LIMIT => output = Some(bytes),
                Err(TryRecvError::Empty) => {}
                _ => {
                    super::stop_stream(&mut child);
                    return Err(failure.into());
                }
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < Duration::from_secs(20) => {
                std::thread::sleep(Duration::from_millis(50))
            }
            _ => {
                super::stop_stream(&mut child);
                return Err(failure.into());
            }
        }
    };
    if !status.success() {
        return Err(failure.into());
    }
    let bytes = output
        .or_else(|| rx.recv_timeout(Duration::from_secs(1)).ok()?.ok())
        .filter(|bytes| bytes.len() as u64 <= CONFIG_LIMIT)
        .ok_or_else(|| failure.to_owned())?;
    String::from_utf8(bytes).map_err(|_| failure.to_owned())
}

pub(super) fn effective_config_digest(engine: &Engine, project: &Project) -> Result<[u8; 32], String> {
    use sha2::{Digest, Sha256};
    let resolved = zeroize::Zeroizing::new(capture(
        compose_query(engine, project.docker(engine, "config").args(["--format", "json"])),
        "Could not verify the effective Compose config. Validate it and review again.",
    )?);
    Ok(Sha256::digest(resolved.as_bytes()).into())
}

fn review(engine: Engine, project: &Project) -> Result<Review, String> {
    project.validate(&engine)?;
    let digest_before = effective_config_digest(&engine, project).ok();
    let options = ["--no-interpolate", "--no-env-resolution"];
    let output = capture(
        compose_query(&engine, project.docker(&engine, "config").args(["--format", "json"]).args(options)),
        "Compose could not review this project. Check the file paths and Compose syntax. Raw diagnostics can include secrets.",
    );
    let output = match output {
        Ok(output) => output,
        Err(error) => {
            let help = capture(
                compose_query(&engine, project.docker(&engine, "config").arg("--help")),
                "Could not check Compose config support.",
            );
            if help.is_ok_and(|help| options.iter().any(|flag| !help.contains(flag))) {
                return Err("Update Docker Compose to a version that supports review without interpolation and env-file resolution.".into());
            }
            return Err(error);
        }
    };
    let model: Value = serde_json::from_str(&output)
        .map_err(|_| "Compose returned an unreadable config.".to_owned())?;
    drop(output);
    let mut review = Review::from_model(&model);
    drop(model);
    if let Some(digest) = digest_before {
        if effective_config_digest(&engine, project)? != digest {
            return Err("The effective Compose config changed during review. Review it again.".into());
        }
        review.effective_digest = Some(digest);
    }
    if review.summary[1].is_none() {
        // Compose assigns image names to build-only services.
        let images = capture(
            compose_query(&engine, project.docker(&engine, "config").args(options).arg("--images")),
            "Compose image summary unavailable.",
        );
        review.summary[1] = images.ok().and_then(|output| {
            let images = output.lines().map(str::trim).filter(|image| !image.is_empty())
                .collect::<std::collections::BTreeSet<_>>();
            images.iter().all(|image| valid_reference(image)).then_some(images.len())
        });
    }
    match verified_service_status(&engine, project) {
        Ok(status) => review.set_service_status(&status),
        Err(error) => review.status_error = Some(error),
    }
    Ok(review)
}

fn verified_service_status(
    engine: &Engine,
    project: &Project,
) -> Result<Vec<ServiceStatus>, String> {
    let output = capture(
        compose_query(
            engine,
            project
                .docker(engine, "ps")
                .args(["--all", "--no-trunc", "--format", "json"]),
        ),
        "Compose service status is unavailable.",
    )?;
    let status = rows::<ServiceStatus>(&output)
        .map_err(|_| "Compose returned unreadable service status.".to_owned())?;
    verify_status_ids(
        &status,
        super::compose_actions::verified_container_ids(engine, project)?,
    )?;
    Ok(status)
}

fn verify_status_ids(
    status: &[ServiceStatus],
    mut verified_ids: std::collections::HashSet<String>,
) -> Result<(), String> {
    if !status.iter().all(|row| verified_ids.remove(&row.id)) || !verified_ids.is_empty() {
        return Err("Compose containers changed during review. Refresh to verify service status.".into());
    }
    Ok(())
}

pub(super) fn observed_project_status(engine: &Engine, project: &Project) -> Result<String, String> {
    let status = verified_service_status(engine, project)?;
    let running = status.iter().filter(|row| row.state == "running").count();
    Ok(format!(
        "Current project inventory: {running} running of {} containers.",
        status.len()
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ServiceStatus {
    #[serde(rename = "ID")]
    id: String,
    service: String,
    state: String,
}

struct Service {
    name: String,
    source: String,
    ports: Vec<Port>,
    status: Option<String>,
}

struct Port {
    label: String,
    public: Option<bool>,
}

struct Review {
    services: Vec<Service>,
    config: String,
    summary: [Option<usize>; 4],
    status_error: Option<String>,
    effective_digest: Option<[u8; 32]>,
}

impl Review {
    fn set_service_status(&mut self, status: &[ServiceStatus]) {
        for service in &mut self.services {
            let count = status
                .iter()
                .filter(|row| row.service == service.name)
                .count();
            let running = status
                .iter()
                .filter(|row| row.service == service.name && row.state == "running")
                .count();
            service.status = Some(if count == 0 {
                "Not created".into()
            } else {
                format!("Running {running}/{count}")
            });
        }
    }

    fn from_model(model: &Value) -> Self {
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

fn port(value: &Value) -> Option<Port> {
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

fn valid_name(name: &str, service: bool) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || b"_-".contains(&byte)
                || (service && (byte.is_ascii_uppercase() || byte == b'.'))
        })
}

fn absolute(engine: &Engine, path: &str) -> bool {
    !path.chars().any(char::is_control)
        && match engine {
            Engine::Local(_) => Path::new(path).is_absolute(),
            Engine::Remote(_) => path.starts_with('/') && !path.contains('\\'),
        }
}

fn parent(engine: &Engine, path: &str) -> Option<String> {
    match engine {
        Engine::Local(_) => Some(Path::new(path).parent()?.to_str()?.to_owned()),
        Engine::Remote(_) => Some(path.rsplit_once('/')?.0.to_owned()).map(|parent| {
            if parent.is_empty() {
                "/".into()
            } else {
                parent
            }
        }),
    }
}

fn create(
    engine: Engine,
    project: Project,
    service: String,
    image: String,
) -> Result<Project, String> {
    project.validate(&engine)?;
    if !valid_name(&service, true) || !valid_reference(&image) {
        return Err("Enter a valid service name and image reference.".into());
    }
    let file = project.files.first().ok_or("Enter the new file path.")?;
    let directory = parent(&engine, file).ok_or("Choose an existing folder for the new file.")?;
    if directory != project.directory {
        return Err("Create the file directly inside the chosen project directory.".into());
    }
    let content = format!("services:\n  {service:?}:\n    image: {image:?}\n");
    match &engine {
        Engine::Local(_) => {
            let mut temporary =
                tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
            temporary
                .write_all(content.as_bytes())
                .and_then(|()| temporary.as_file().sync_all())
                .map_err(|error| error.to_string())?;
            temporary.persist_noclobber(file).map_err(|_| {
                "Could not create the Compose file. The destination may already exist.".to_owned()
            })?;
        }
        Engine::Remote(ssh) => {
            let temp =
                super::quote_posix(&format!("{directory}/.server-launcher-compose.XXXXXXXX"));
            let script = format!(
                r#"umask 077
temp=$(mktemp -- {temp}) || exit 1
trap 'rm -f -- "$temp"' 0
trap 'exit 125' HUP INT TERM
printf '%s' {} > "$temp" || exit 1
ln -T -- "$temp" {}
"#,
                super::quote_posix(&content),
                super::quote_posix(file)
            );
            capture(crate::remote::build_docker_binary_ssh_command(&ssh.host, &script),
                "Could not confirm creation of the remote Compose file. Check the path and whether the file already exists.")?;
        }
    }
    Ok(project)
}

#[derive(Default, PartialEq)]
enum Filter {
    #[default]
    All,
    Running,
    Stopped,
}

#[derive(Default, PartialEq)]
enum Detail {
    #[default]
    Services,
    Config,
    Logs,
}

#[derive(Default)]
struct Editor {
    create: bool,
    name: String,
    directory: String,
    files: String,
    service: String,
    image: String,
    error: Option<String>,
}

#[derive(Default)]
pub struct Compose {
    target: Option<JobTarget>,
    opened: Vec<(JobTarget, Project)>,
    rows: Vec<ProjectRow>,
    list_request: Option<Receiver<Result<Inventory, String>>>,
    list_error: Option<String>,
    list_loaded: bool,
    unavailable: bool,
    list_at: Option<Instant>,
    list_revision: u64,
    filter: Filter,
    search: String,
    selected: Option<Project>,
    editor: Option<Editor>,
    pending_create: Option<Receiver<Result<Project, String>>>,
    review: Option<Result<Review, String>>,
    pending_review: Option<Receiver<Result<Review, String>>>,
    validation: Option<Result<(), String>>,
    pending_validation: Option<Receiver<Result<(), String>>>,
    detail: Detail,
    actions: super::compose_actions::Actions,
    logs: super::logs::Logs,
}

impl Compose {
    pub fn count(&self, engine: &Engine) -> Option<usize> {
        (self.target.as_ref() == Some(&engine.job_target()) && self.list_loaded)
            .then_some(self.rows.len())
    }

    pub fn invalidate(&mut self) {
        self.list_at = None;
    }

    pub fn close_editor(&mut self) {
        self.actions.close();
        self.logs.close();
        if self.pending_create.is_none() {
            self.editor = None;
        }
    }

    pub fn available(&self, engine: &Engine) -> bool {
        self.target.as_ref() == Some(&engine.job_target()) && self.list_loaded && !self.unavailable
    }

    pub fn open_editor(&mut self, create: bool) {
        if self.pending_create.is_none() {
            self.editor = Some(Editor {
                create,
                ..Editor::default()
            });
        }
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        engine_name: &str,
        revision: u64,
        queue: &mut super::jobs::JobQueue,
        stale: bool,
    ) {
        let target = engine.job_target();
        if self.target.as_ref() != Some(&target) {
            let opened = std::mem::take(&mut self.opened);
            self.actions.close();
            let actions = std::mem::take(&mut self.actions);
            *self = Self {
                target: Some(target.clone()),
                opened,
                actions,
                ..Self::default()
            };
        }
        if let Some(result) = poll(&mut self.list_request) {
            match result {
                Ok(Inventory::Available(projects)) => {
                    self.rows = projects;
                    self.list_loaded = true;
                    self.unavailable = false;
                    self.list_error = None;
                }
                Ok(Inventory::PluginUnavailable) => {
                    self.unavailable = true;
                    self.list_loaded = false;
                }
                Err(error) => self.list_error = Some(error),
            }
        }
        if let Some(result) = poll(&mut self.pending_review) {
            self.review = Some(result);
        }
        if self.actions.tick(ui.ctx(), engine) {
            self.invalidate();
            if let Some(project) = self.selected.clone() {
                self.pending_review =
                    Some(spawn(ui, engine, move |engine| review(engine, &project)));
            }
        }
        if let Some(result) = poll(&mut self.pending_validation) {
            self.validation = Some(result);
        }
        if let Some(result) = poll(&mut self.pending_create) {
            match result {
                Ok(project) => {
                    self.editor = None;
                    self.open_project(ui, engine, project);
                }
                Err(error) => {
                    if let Some(editor) = &mut self.editor {
                        editor.error = Some(error);
                    }
                }
            }
        }
        if self.list_request.is_none()
            && (self.list_at.is_none() || (!self.unavailable && self.list_revision != revision))
        {
            let wait = self.list_at.map_or(Duration::ZERO, |time| {
                Duration::from_secs(2).saturating_sub(time.elapsed())
            });
            if wait.is_zero() {
                self.list_revision = revision;
                self.list_at = Some(Instant::now());
                self.list_request = Some(spawn(ui, engine, list));
            } else {
                ui.ctx().request_repaint_after(wait);
            }
        }
        if self.unavailable {
            frame(ui, |ui| {
                ui.colored_label(page::theme(ui).warning, "Docker Compose plugin unavailable");
                ui.label("Install or update the Docker Compose plugin on this engine’s machine, then refresh.");
            });
            return;
        }
        if self.editor.is_some() {
            self.render_editor(ui, engine, engine_name);
        }
        let mut chosen = None;
        page::resource_panes(ui, |ui, pane| match pane {
            page::Pane::List => chosen = self.projects(ui, &target),
            page::Pane::Detail => self.details(ui, engine, engine_name, stale),
        });
        if let Some(project) = chosen {
            self.select(ui, engine, project);
        }
        self.actions
            .show_confirm(ui, engine, engine_name, queue, stale);
    }

    fn open_project(&mut self, ui: &Ui, engine: &Engine, project: Project) {
        let target = engine.job_target();
        if !self
            .opened
            .iter()
            .any(|(existing, item)| *existing == target && *item == project)
        {
            self.opened.push((target, project.clone()));
        }
        self.select(ui, engine, project);
    }

    fn select(&mut self, ui: &Ui, engine: &Engine, project: Project) {
        self.logs.close();
        self.actions.close();
        self.selected = Some(project.clone());
        self.validation = None;
        self.pending_validation = None;
        self.review = None;
        self.pending_review = Some(spawn(ui, engine, move |engine| review(engine, &project)));
    }

    fn projects(&mut self, ui: &mut Ui, target: &JobTarget) -> Option<Project> {
        let mut chosen = None;
        frame(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                page::search(ui, &mut self.search, "Search projects");
                page::filter(ui, &mut self.filter, Filter::All, "All");
                page::filter(ui, &mut self.filter, Filter::Running, "Running");
                page::filter(ui, &mut self.filter, Filter::Stopped, "Stopped");
            });
            if let Some(error) = &self.list_error {
                ui.colored_label(page::theme(ui).danger, error);
            }
            if !self.list_loaded && self.list_request.is_some() {
                ui.spinner();
            }
            let query = self.search.trim().to_lowercase();
            let name_width = ui.available_width() * 0.59;
            let status_width = (ui.available_width() - name_width - 26.0).max(0.0);
            page::table_header(ui, &[("PROJECT", name_width), ("STATUS", status_width)]);
            egui::ScrollArea::vertical()
                .id_salt("compose-projects")
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    let mut index = 0;
                    let mut record =
                        |ui: &mut Ui, project: &Project, status: &str, running: Option<bool>| {
                            if (self.filter == Filter::Running && running != Some(true))
                                || (self.filter == Filter::Stopped && running != Some(false))
                                || !(project.name.contains(&query)
                                    || project.directory.to_lowercase().contains(&query))
                            {
                                return;
                            }
                            let selected = self.selected.as_ref() == Some(project);
                            let fill = if selected {
                                page::theme(ui).bg_card_active
                            } else if index % 2 == 0 {
                                page::theme(ui).bg_subtle
                            } else {
                                page::theme(ui).bg_card
                            };
                            index += 1;
                            egui::Frame::none()
                                .fill(fill)
                                .rounding(7.0)
                                .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        page::column(ui, name_width, 0.0,
                                            |ui| {
                                                let name = egui::Label::new(RichText::new(&project.name).strong())
                                                    .truncate()
                                                    .sense(egui::Sense::click());
                                                if ui.add(name).on_hover_text(&project.name).clicked() {
                                                    chosen = Some(project.clone());
                                                }
                                                ui.add(egui::Label::new(
                                                    RichText::new(&project.directory).small().color(page::theme(ui).text_muted),
                                                ).truncate()).on_hover_text(&project.directory);
                                            },
                                        );
                                        page::column(ui, status_width, 20.0, |ui| {
                                            let p = page::theme(ui);
                                            chip(ui, status, if running == Some(true) { p.success } else { p.text_muted });
                                        });
                                    });
                                });
                        };
                    for row in &self.rows {
                        record(ui, &row.project, &row.status, Some(row.running));
                    }
                    for (engine, project) in &self.opened {
                        if engine == target && !self.rows.iter().any(|row| &row.project == project)
                        {
                            record(ui, project, "Opened", None);
                        }
                    }
                    if index == 0 && self.list_loaded {
                        ui.label("No Compose projects match these filters.");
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
        stale: bool,
    ) {
        frame(ui, |ui| {
            let Some(project) = self.selected.clone() else {
                ui.label("Open or select a Compose project to review it.");
                return;
            };
            ui.label(
                RichText::new(&project.name)
                    .text_style(egui::TextStyle::Heading)
                    .strong()
                    .color(page::theme(ui).text_primary),
            );
            ui.label(RichText::new(engine_name).color(page::theme(ui).text_muted));
            for file in &project.files {
                ui.add(egui::Label::new(RichText::new(file).color(page::theme(ui).text_muted)).truncate())
                    .on_hover_text(file);
            }
            self.actions.controls(
                ui,
                engine,
                &project,
                stale,
                self.review.as_ref().and_then(|review| review.as_ref().ok()?.effective_digest),
            );
            self.actions.show_status(ui, engine, &project);
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(self.pending_review.is_none(), egui::Button::new("Review config"))
                    .on_disabled_hover_text("A config review is running.").clicked() {
                    let project = project.clone();
                    self.pending_review = Some(spawn(ui, engine, move |engine| review(engine, &project)));
                }
                if ui.add_enabled(self.pending_validation.is_none(), egui::Button::new("Validate config"))
                    .on_disabled_hover_text("Validation is running.").clicked() {
                    self.validation = None;
                    let project = project.clone();
                    self.pending_validation = Some(spawn(ui, engine, move |engine| {
                        capture(compose_query(&engine, project.docker(&engine, "config").arg("--quiet")),
                            "Compose could not validate the config. Check the YAML, required variables and related files.").map(|_| ())
                    }));
                }
                match &self.validation {
                    Some(Ok(())) => chip(ui, "Config valid", page::theme(ui).success),
                    Some(Err(error)) => { ui.colored_label(page::theme(ui).danger, error); }
                    None if self.pending_validation.is_some() => { ui.spinner(); }
                    None => {}
                }
            });
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.detail, Detail::Services, "Services");
                ui.selectable_value(&mut self.detail, Detail::Config, "Config");
                ui.selectable_value(&mut self.detail, Detail::Logs, "Logs");
            });
            if self.detail == Detail::Logs {
                let engine = engine.clone();
                self.logs.render_with(ui, stale, move |follow| {
                    super::compose_actions::logs_command(&engine, &project, follow)
                });
                return;
            }
            self.logs.close();
            egui::ScrollArea::vertical()
                .id_salt("compose-details")
                .max_height(ui.available_height())
                .show(ui, |ui| match &self.review {
                    Some(Ok(review)) if self.detail == Detail::Config => {
                        ui.horizontal_wrapped(|ui| {
                            for (name, count) in ["Services", "Images", "Volumes", "Networks"]
                                .into_iter()
                                .zip(review.summary)
                            {
                                if let Some(count) = count {
                                    chip(ui, &format!("{name} {count}"), page::theme(ui).text_muted);
                                }
                            }
                        });
                        ui.label(
                            RichText::new(
                                "Redacted config summary · variables are not interpolated",
                            )
                            .color(page::theme(ui).text_muted),
                        );
                        page::code(ui, &review.config);
                    }
                    Some(Ok(review)) => {
                        if let Some(error) = &review.status_error {
                            ui.colored_label(page::theme(ui).warning, error);
                        }
                        if review.services.is_empty() {
                            ui.label("The config has no available service definitions.");
                        } else {
                            service_rows(ui, &review.services);
                        }
                    }
                    Some(Err(error)) => {
                        ui.colored_label(page::theme(ui).danger, error);
                    }
                    None => {
                        ui.spinner();
                    }
                });
        });
    }

    fn render_editor(&mut self, ui: &Ui, engine: &Engine, engine_name: &str) {
        let editor = self.editor.as_mut().expect("editor open");
        let mut dismiss = false;
        let mut opened = None;
        let title = if editor.create { "New Compose Project" } else { "Open Compose Project" };
        page::dialog(ui.ctx(), "compose-project-editor", title)
            .default_width(460.0)
            .show(ui.ctx(), |ui| {
                page::dialog_style(ui);
                ui.label(engine_name);
                field(ui, "Project name", "my-project", &mut editor.name);
                field(ui, "Project directory on this machine", "Absolute path", &mut editor.directory);
                ui.label(if editor.create { "New Compose file path" } else { "Compose files on this machine, one absolute path per line" });
                ui.add(egui::TextEdit::multiline(&mut editor.files).desired_width(420.0).desired_rows(2));
                if !editor.create && matches!(engine, Engine::Local(_)) && ui.button("Browse files").clicked() {
                    if let Some(files) = rfd::FileDialog::new().add_filter("Compose YAML", &["yaml", "yml"]).pick_files() {
                        if let Some(first) = files.first().and_then(|path| path.parent()) {
                            editor.directory = first.to_string_lossy().into_owned();
                        }
                        editor.files = files.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>().join("\n");
                    }
                }
                if editor.create {
                    field(ui, "Service name", "web", &mut editor.service);
                    field(ui, "Service image", "nginx:alpine", &mut editor.image);
                    ui.label(RichText::new("Creates one Compose file in an existing directory. Existing files are preserved.").color(page::theme(ui).text_muted));
                }
                if let Some(error) = &editor.error { ui.colored_label(page::theme(ui).danger, error); }
                if self.pending_create.is_some() { ui.spinner(); }
                ui.horizontal(|ui| {
                    if ui.add_enabled(self.pending_create.is_none(), egui::Button::new("Cancel")).clicked() { dismiss = true; }
                    let button = page::primary(ui, if editor.create { "Create file" } else { "Open project" });
                    if ui.add_enabled(self.pending_create.is_none(), button).clicked() {
                        let project = Project {
                            name: editor.name.trim().into(),
                            directory: editor.directory.trim().into(),
                            files: editor.files.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect(),
                        };
                        if let Err(error) = project.validate(engine) {
                            editor.error = Some(error);
                        } else if editor.create && project.files.len() != 1 {
                            editor.error = Some("Enter exactly one new Compose file path.".into());
                        } else if editor.create {
                            let service = editor.service.trim().to_owned();
                            let image = editor.image.trim().to_owned();
                            editor.error = None;
                            self.pending_create = Some(spawn(ui, engine, move |engine| create(engine, project, service, image)));
                        } else {
                            opened = Some(project);
                            dismiss = true;
                        }
                    }
                });
            });
        if dismiss {
            self.editor = None;
        }
        if let Some(project) = opened {
            self.open_project(ui, engine, project);
        }
    }
}

fn frame(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    egui::Frame::none()
        .fill(page::theme(ui).bg_card)
        .rounding(12.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}

fn field(ui: &mut Ui, name: &str, hint: &str, value: &mut String) {
    ui.label(name);
    ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(hint)
            .desired_width(420.0),
    );
}

fn service_rows(ui: &mut Ui, services: &[Service]) {
    let width = (ui.available_width() - 30.0).max(0.0);
    let inline_ports = width >= 360.0;
    let widths = if inline_ports {
        [width * 0.19, width * 0.24, width * 0.24, width * 0.33]
    } else {
        [width * 0.28, width * 0.34, width * 0.38, 0.0]
    };
    let columns = [("SERVICE", widths[0]), ("IMAGE", widths[1]), ("STATUS", widths[2]), ("PORTS", widths[3])];
    page::table_header(ui, &columns[..if inline_ports { 4 } else { 3 }]);
    let mut warn_exposure = false;
    for (index, service) in services.iter().enumerate() {
        let fill = if index % 2 == 0 {
            page::theme(ui).bg_subtle
        } else {
            page::theme(ui).bg_card
        };
        egui::Frame::none()
            .fill(fill)
            .rounding(7.0)
            .inner_margin(6.0)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    super::containers::cell(ui, &service.name, widths[0], page::theme(ui).text_primary);
                    super::containers::cell(ui, &service.source, widths[1], page::theme(ui).text_primary);
                    let status = service.status.as_deref().unwrap_or("Unavailable");
                    page::column(ui, widths[2], 20.0,
                        |ui| {
                            let color = if status.starts_with("Running") {
                                page::theme(ui).success
                            } else {
                                page::theme(ui).text_muted
                            };
                            chip(ui, status, color);
                        },
                    );
                    if inline_ports {
                        let ports = service.ports.iter().map(|port| port.label.as_str()).collect::<Vec<_>>().join(", ");
                        super::containers::cell(
                            ui, if ports.is_empty() { "—" } else { &ports }, widths[3], page::theme(ui).text_secondary,
                        );
                    }
                });
                for port in &service.ports {
                    if inline_ports && port.public == Some(false) {
                        continue;
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(&port.label);
                        let warning = match port.public {
                            Some(true) => Some("Public"),
                            Some(false) => None,
                            None => Some("Exposure unknown"),
                        };
                        if let Some(label) = warning {
                            warn_exposure = true;
                            chip(ui, label, page::theme(ui).warning);
                        }
                    });
                }
            });
    }
    if warn_exposure {
        ui.colored_label(
            page::theme(ui).warning,
            "Published ports can bypass host firewall rules.",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_projects_only_safe_fields() {
        let model = json!({
            "services": {
                "app": {
                    "image": "nginx:alpine",
                    "environment": {"PASSWORD": "never-display"},
                    "build": {"args": {"TOKEN": "never-display"}},
                    "command": "never-display",
                    "ports": [{"target": 80, "published": "8080", "host_ip": "127.0.0.1"}]
                }
            },
            "volumes": {"cache": {"driver_opts": {"secret": "never-display"}}},
            "networks": {"public": {}}
        });
        let review = Review::from_model(&model);
        assert!(!review.config.contains("never-display"));
        assert!(review.config.contains("[redacted]"));
        assert!(review.config.contains("cache"));
        assert_eq!(review.summary, [Some(1); 4]);
        assert_eq!(review.services[0].ports[0].public, Some(false));
        assert_eq!(
            port(&json!({"target": 80, "published": "8080"}))
                .unwrap()
                .public,
            Some(true)
        );
    }

    #[test]
    fn compose_review_shows_port_ranges_and_dynamic_bind_addresses() {
        let review = Review::from_model(&json!({
            "services": { "app": { "image": "nginx:alpine", "ports": [
                {"target": 80, "published": "8000-8009"},
                {"target": 81, "host_ip": "127.0.0.1"},
                {"target": 82},
                {"target": 83, "published": "0", "host_ip": "::1", "protocol": "udp"},
                "${BIND_HOST}:${APP_PORT}:84"
            ] } }
        }));
        let ports = &review.services[0].ports;
        assert_eq!(
            ports
                .iter()
                .map(|port| (port.label.as_str(), port.public))
                .collect::<Vec<_>>(),
            [
                ("0.0.0.0:8000-8009 → 80/tcp", Some(true)),
                ("Dynamic host port on 127.0.0.1 → 81/tcp", Some(false)),
                ("Dynamic host port on 0.0.0.0 → 82/tcp", Some(true)),
                ("Dynamic host port on [::1] → 83/udp", Some(false)),
                ("Unresolved port mapping", None),
            ]
        );
        assert!(review.config.contains("Unresolved port mapping"));
        assert!(!review.config.contains("BIND_HOST"));
    }

    #[test]
    fn compose_review_uses_only_identity_checked_service_status() {
        let mut review = Review::from_model(&json!({
            "services": { "app": { "image": "nginx:alpine" } }
        }));
        let id = "a".repeat(64);
        let rows = vec![ServiceStatus {
            id: id.clone(),
            service: "app".into(),
            state: "running".into(),
        }];
        assert!(verify_status_ids(&rows, ["b".repeat(64)].into()).is_err());
        assert!(review.services[0].status.is_none());
        verify_status_ids(&rows, [id].into()).unwrap();
        review.set_service_status(&rows);
        assert_eq!(review.services[0].status.as_deref(), Some("Running 1/1"));
    }

    #[test]
    fn compose_list_accepts_array_and_line_formats() {
        let item = r#"{"Name":"fixture","Status":"running(1)","ConfigFiles":"/tmp/compose.yaml"}"#;
        assert_eq!(rows::<Listed>(item).unwrap().len(), 1);
        assert_eq!(
            rows::<Listed>(&format!("[{item}]")).unwrap()[0].name,
            "fixture"
        );
    }

    #[test]
    fn compose_command_pins_explicit_file_directory_and_project() {
        let engine = Engine::Local(super::super::EngineTarget::new("default").unwrap());
        let project = Project {
            name: "test".into(),
            directory: "/tmp/my project".into(),
            files: vec!["/tmp/my project/compose.yaml".into()],
        };
        assert_eq!(
            project.docker(&engine, "config").argv(),
            [
                "--context",
                "default",
                "compose",
                "--project-directory",
                "/tmp/my project",
                "-p",
                "test",
                "-f",
                "/tmp/my project/compose.yaml",
                "config"
            ]
        );
    }
}
