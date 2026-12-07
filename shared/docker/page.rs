use super::{
    discover_local_engine, engine_block_reason, events::Events, Engine, LocalEngineDiscovery,
    ProbeFailure, SshDockerFailure, SshEngine,
};
use crate::config::SshRemoteHost;
use egui::{Color32, ComboBox, Frame, RichText, Ui};
use std::sync::mpsc::{self, Receiver, TryRecvError};

const BACKGROUND: Color32 = Color32::from_rgb(13, 16, 27);
pub(super) const PANEL: Color32 = Color32::from_rgb(21, 25, 41);
const BUTTON: Color32 = Color32::from_rgb(38, 44, 61);
pub(super) const TEXT: Color32 = Color32::from_rgb(238, 241, 248);
pub(super) const MUTED: Color32 = Color32::from_rgb(143, 152, 179);
pub(super) const ONLINE: Color32 = Color32::from_rgb(46, 225, 154);
pub(super) const WARNING: Color32 = Color32::from_rgb(245, 185, 66);
pub(super) const DANGER: Color32 = Color32::from_rgb(255, 138, 147);

pub const PAGE_BACKGROUND: Color32 = BACKGROUND;
#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum View {
    #[default]
    Containers,
    Images,
    Builds,
    Compose,
    Volumes,
    Networks,
    Jobs,
}

const VIEWS: &[View] = &[
    View::Containers,
    View::Images,
    View::Builds,
    View::Compose,
    View::Volumes,
    View::Networks,
    View::Jobs,
];

enum Connection {
    Online(String, Engine),
    Blocked(String),
    Unavailable(&'static str, String),
}

pub(super) fn discover_build_engine(host: Option<SshRemoteHost>) -> Result<Engine, String> {
    let connection = match host {
        Some(host) => remote_connection(host),
        None => match discover_local_engine() {
            LocalEngineDiscovery::Online(info) => return Ok(Engine::Local(info.target)),
            LocalEngineDiscovery::Blocked(reason) => Connection::Blocked(reason),
            LocalEngineDiscovery::Unavailable(failure) => show_failure(failure),
        },
    };
    match connection {
        Connection::Online(_, engine) => Ok(engine),
        Connection::Blocked(reason) | Connection::Unavailable(_, reason) => Err(reason),
    }
}

#[derive(Clone, Copy)]
pub(super) enum ImageHandoff {
    View,
    Create {
        published: u16,
        container: u16,
        exposed: bool,
    },
    Tag,
    Push,
}

pub(super) struct BuiltImageHandoff {
    pub(super) machine: String,
    pub(super) binding: Option<String>,
    pub(super) target: super::jobs::JobTarget,
    pub(super) id: String,
    pub(super) tag: String,
    pub(super) action: ImageHandoff,
}

#[derive(Default)]
pub struct DockerPage {
    target: String,
    pending: Option<Receiver<Connection>>,
    connection: Option<Connection>,
    events: Option<Events>,
    view: View,
    containers: super::containers::Containers,
    images: super::images::Images,
    image_actions: super::image_actions::ImageActions,
    builds: super::builds::Builds,
    compose: super::compose::Compose,
    volumes: super::volumes::Volumes,
    networks: super::networks::Networks,
    lifecycle: super::lifecycle::Lifecycle,
    jobs: super::jobs::JobQueue,
    jobs_view: super::jobs_view::JobsView,
    maintenance: super::maintenance::Maintenance,
    create: super::create::Create,
    creation_jobs: Vec<(super::jobs::Job, super::jobs::JobState)>,
    dockerize_handoff: Option<BuiltImageHandoff>,
    dockerize_existing: Option<(String, String, String)>,
}

impl DockerPage {
    pub(super) fn submit_dockerize(
        &mut self,
        engine: Engine,
        directory: String,
        image: String,
        context: super::builds::ReviewedContext,
        console: (super::builds::ServerConsole, egui::Context),
    ) -> Result<super::jobs::Job, String> {
        self.builds
            .submit_dockerize(&mut self.jobs, engine, directory, image, context, console)
    }

    pub(super) fn queue_image_handoff(&mut self, handoff: BuiltImageHandoff) {
        self.dockerize_handoff = Some(handoff);
        self.target.clear();
    }

    pub(super) fn queue_existing_build(
        &mut self,
        machine: String,
        directory: String,
        image: String,
    ) {
        self.dockerize_existing = Some((machine, directory, image));
        self.target.clear();
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        selected: &str,
        hosts: &[SshRemoteHost],
    ) -> Option<String> {
        let host = hosts.iter().find(|host| host.id == selected);
        let identity = host
            .map(crate::ssh_credentials::binding)
            .unwrap_or_else(|| selected.into());
        if self.target != identity {
            self.target = identity;
            self.refresh(ui, selected, host);
        }
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(connection) => {
                    self.connection = Some(connection);
                    self.pending = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.connection = Some(Connection::Unavailable(
                        "Probe failed",
                        "Refresh to try again.".into(),
                    ));
                    self.pending = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }

        if let Some(Connection::Online(_, engine)) = &self.connection {
            if self.events.is_none() {
                self.events = Some(Events::start(engine.clone(), ui.ctx().clone()));
                self.containers.invalidate();
                self.images.invalidate();
                self.compose.invalidate();
                self.volumes.invalidate();
                self.networks.invalidate();
            }
        }
        let stale = self
            .events
            .as_ref()
            .is_some_and(|events| !events.state().live);

        let connection = match (&self.connection, self.events.as_ref()) {
            (Some(Connection::Online(_, engine)), Some(events)) => Some((engine, events.state())),
            _ => None,
        };
        self.jobs_view.reconcile(ui, &self.jobs, connection);
        if let Some(Connection::Online(_, engine)) = &self.connection {
            if let Some((machine, directory, image)) = self.dockerize_existing.take() {
                if machine == selected {
                    self.view = View::Builds;
                    self.builds.open_existing(directory, image);
                }
            }
            if let Some(BuiltImageHandoff {
                machine,
                binding,
                target,
                id,
                tag,
                action,
            }) = self.dockerize_handoff.take()
            {
                if machine == selected
                    && binding == host.map(crate::ssh_credentials::binding)
                    && target == engine.job_target()
                {
                    self.view = View::Images;
                    self.images.focus(id.clone(), tag.clone());
                    match action {
                        ImageHandoff::View => {}
                        ImageHandoff::Create {
                            published,
                            container,
                            exposed,
                        } => {
                            self.view = View::Containers;
                            self.create = super::create::Create::from_image(id, tag);
                            self.create
                                .set_published_port(published, container, exposed);
                        }
                        ImageHandoff::Tag => self.image_actions.open_tag(id, tag),
                        ImageHandoff::Push => self.image_actions.open_push(id, tag),
                    }
                } else {
                    ui.colored_label(
                        WARNING,
                        "The selected engine changed since the build. Image action canceled.",
                    );
                }
            }
        }
        let target_label = |host: &SshRemoteHost| format!("{} · SSH", host.name);
        let mut next = selected.to_owned();
        Frame::none()
            .fill(PANEL)
            .rounding(12.0)
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Docker").size(23.0).strong().color(TEXT));
                    let (label, color) = match &self.connection {
                        Some(Connection::Online(..)) if stale => {
                            ("Live updates unavailable", WARNING)
                        }
                        Some(Connection::Online(..)) => ("Engine online", ONLINE),
                        Some(Connection::Blocked(_)) => ("Blocked", WARNING),
                        Some(Connection::Unavailable(label, _)) => (*label, DANGER),
                        None => ("Checking engine", MUTED),
                    };
                    Frame::none()
                        .fill(color.gamma_multiply(0.26))
                        .rounding(100.0)
                        .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(format!("●  {label}")).strong().color(color));
                        });
                    ui.scope(|ui| {
                        ui.visuals_mut().widgets.inactive.bg_fill = BUTTON;
                        ComboBox::from_id_salt("docker-target")
                            .selected_text(
                                host.map(target_label).unwrap_or_else(|| "This PC".into()),
                            )
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut next, "local".to_owned(), "This PC");
                                for host in hosts {
                                    ui.selectable_value(
                                        &mut next,
                                        host.id.clone(),
                                        target_label(host),
                                    );
                                }
                            });
                    });
                    if self.view == View::Containers
                        && matches!(&self.connection, Some(Connection::Online(..)))
                        && ui.button("New Container").clicked()
                    {
                        self.create.open = true;
                    }
                    if self.view == View::Images
                        && matches!(&self.connection, Some(Connection::Online(..)))
                        && ui.button("Pull Image").clicked()
                    {
                        self.image_actions.open_pull();
                    }
                    if self.view == View::Images
                        && matches!(&self.connection, Some(Connection::Online(..)))
                        && ui.button("Import Image").clicked()
                    {
                        self.image_actions.open_import();
                    }
                    if self.view == View::Builds
                        && matches!(&self.connection, Some(Connection::Online(..)))
                        && ui.button("New Build").clicked()
                    {
                        self.builds.open = true;
                    }
                    if self.view == View::Compose {
                        if let Some(Connection::Online(_, engine)) = &self.connection {
                            let ready = self.compose.available(engine);
                            for (label, create) in [("Open Project", false), ("New", true)] {
                                if ui
                                    .add_enabled(ready, egui::Button::new(label))
                                    .on_disabled_hover_text(
                                        "Docker Compose must be available on the selected machine.",
                                    )
                                    .clicked()
                                {
                                    self.compose.open_editor(create);
                                }
                            }
                        }
                    }
                    if self.view == View::Volumes {
                        if let Some(Connection::Online(_, engine)) = &self.connection {
                            if ui
                                .add_enabled(!stale, egui::Button::new("Create Volume"))
                                .on_disabled_hover_text("Wait for the engine connection.")
                                .clicked()
                            {
                                self.volumes.open_create(engine);
                            }
                        }
                    }
                    if self.view == View::Networks {
                        if let Some(Connection::Online(_, engine)) = &self.connection {
                            if ui
                                .add_enabled(!stale, egui::Button::new("Create Network"))
                                .on_disabled_hover_text("Wait for the engine connection.")
                                .clicked()
                            {
                                self.networks.open_create(engine);
                            }
                        }
                    }
                    if self.view == View::Jobs {
                        if let Some(Connection::Online(_, engine)) = &self.connection {
                            if ui
                                .add_enabled(!stale, egui::Button::new("Disk Usage"))
                                .on_disabled_hover_text("Wait for the engine connection.")
                                .clicked()
                            {
                                self.maintenance.open(ui, engine);
                            }
                        }
                    }
                    let button = egui::Button::new(RichText::new("Refresh").color(TEXT))
                        .fill(BUTTON)
                        .stroke(egui::Stroke::NONE)
                        .rounding(8.0);
                    if ui
                        .add_enabled(self.pending.is_none(), button)
                        .on_disabled_hover_text("An engine check is already running.")
                        .clicked()
                    {
                        self.refresh(ui, selected, host);
                    }
                });
                match &self.connection {
                    Some(Connection::Online(meta, _)) => {
                        ui.label(RichText::new(meta).color(MUTED));
                    }
                    Some(Connection::Unavailable(_, message) | Connection::Blocked(message)) => {
                        ui.label(RichText::new(message).color(TEXT));
                    }
                    None => {
                        ui.spinner();
                    }
                }
            });
        if let Some(Connection::Online(_, engine)) = &self.connection {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for view in VIEWS {
                    let (label, count) = match view {
                        View::Containers => ("Containers", self.containers.count()),
                        View::Images => ("Images", self.images.count()),
                        View::Builds => ("Builds", Some(self.builds.count(engine))),
                        View::Compose => ("Compose", self.compose.count(engine)),
                        View::Volumes => ("Volumes", self.volumes.count(engine)),
                        View::Networks => ("Networks", self.networks.count(engine)),
                        View::Jobs => ("Jobs", Some(self.jobs_view.active_count(&self.jobs))),
                    };
                    let label =
                        count.map_or_else(|| label.to_owned(), |count| format!("{label}  {count}"));
                    let fill = if self.view == *view {
                        Color32::from_rgb(12, 126, 252)
                    } else {
                        PANEL
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(label).strong().color(TEXT))
                                .fill(fill)
                                .stroke(egui::Stroke::NONE)
                                .rounding(8.0)
                                .selected(self.view == *view),
                        )
                        .clicked()
                    {
                        self.view = *view;
                        self.containers.close_streams();
                        self.create = Default::default();
                        self.image_actions.close_review();
                        self.builds.reset_editor();
                        self.compose.close_editor();
                        self.volumes.close_form();
                        self.networks.close_form();
                        self.maintenance.close();
                    }
                }
            });
            ui.add_space(8.0);
            let revision = self
                .events
                .as_ref()
                .map_or(0, |events| events.state().revision);
            let name = host.map(target_label).unwrap_or_else(|| "This PC".into());
            let engine_name = format!("{name} · {}", engine.target().context());
            for (job, last_state) in &mut self.creation_jobs {
                let snapshot = job.snapshot();
                if snapshot.target != engine.job_target() {
                    continue;
                }
                if matches!(
                    snapshot.state,
                    super::jobs::JobState::Queued | super::jobs::JobState::Running
                ) {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(250));
                } else if snapshot.state != *last_state {
                    self.containers.invalidate();
                }
                *last_state = snapshot.state;
            }
            if let Some((job, _)) = self
                .creation_jobs
                .iter()
                .rev()
                .find(|(job, _)| job.snapshot().target == engine.job_target())
            {
                ui.label(super::create::job_message(job.snapshot().state));
            }
            if let Some(job) = self
                .create
                .render(ui, engine, &engine_name, &mut self.jobs, stale)
            {
                self.creation_jobs
                    .push((job, super::jobs::JobState::Queued));
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(250));
            }
            match self.view {
                View::Containers => {
                    self.containers.render(
                        ui,
                        engine,
                        revision,
                        &mut self.lifecycle,
                        &mut self.jobs,
                        &engine_name,
                        stale,
                    );
                }
                View::Images => {
                    if self
                        .image_actions
                        .render(ui, engine, &engine_name, &mut self.jobs, stale)
                    {
                        self.images.invalidate();
                    }
                    self.images
                        .render(ui, engine, revision, &mut self.image_actions, stale);
                    if let Some((id, label)) = self.image_actions.take_create_request() {
                        self.image_actions.close_review();
                        self.view = View::Containers;
                        self.create = super::create::Create::from_image(id, label);
                        ui.ctx().request_repaint();
                    }
                }
                View::Builds => self
                    .builds
                    .render(ui, engine, &engine_name, &mut self.jobs, stale),
                View::Compose => {
                    self.compose
                        .render(ui, engine, &engine_name, revision, &mut self.jobs, stale)
                }
                View::Volumes => {
                    if let Some(id) = self.volumes.render(
                        ui,
                        engine,
                        &engine_name,
                        revision,
                        &mut self.jobs,
                        stale,
                    ) {
                        self.volumes.close_form();
                        self.view = View::Containers;
                        self.lifecycle.clear_review();
                        self.containers.view_container(ui, engine, id);
                        ui.ctx().request_repaint();
                    }
                }
                View::Networks => {
                    if let Some(id) = self.networks.render(
                        ui,
                        engine,
                        &engine_name,
                        revision,
                        &mut self.jobs,
                        stale,
                    ) {
                        self.networks.close_form();
                        self.view = View::Containers;
                        self.lifecycle.clear_review();
                        self.containers.view_container(ui, engine, id);
                        ui.ctx().request_repaint();
                    }
                }
                View::Jobs => {
                    self.jobs_view
                        .render(ui, &self.jobs, (!stale).then_some(engine));
                    self.maintenance
                        .render(ui, engine, &engine_name, stale, &mut self.jobs);
                }
            }
        } else {
            ui.add_space(8.0);
            if ui
                .selectable_label(self.view == View::Jobs, "Jobs")
                .clicked()
            {
                self.view = View::Jobs;
            }
            if self.view == View::Jobs {
                self.jobs_view.render(ui, &self.jobs, None);
            }
        }
        (next != selected).then_some(next)
    }

    pub fn stop_events(&mut self) {
        self.events = None;
        self.jobs_view.disconnected();
        self.maintenance.close();
        self.builds.reset_editor();
        self.compose.close_editor();
        self.volumes.close_form();
        self.networks.close_form();
        self.image_actions.close_review();
        self.containers.close_streams();
        self.create = Default::default();
    }

    fn refresh(&mut self, ui: &Ui, selected: &str, host: Option<&SshRemoteHost>) {
        self.connection = None;
        self.stop_events();
        self.containers = Default::default();
        self.images = Default::default();
        self.lifecycle.clear_review();
        let local = selected == "local";
        let host = host.cloned();
        let ctx = ui.ctx().clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("docker-discovery".into())
            .spawn(move || {
                let result = match (local, host) {
                    (true, _) => match discover_local_engine() {
                        LocalEngineDiscovery::Online(info) => {
                            let root = match info.rootless {
                                Some(true) => "rootless",
                                Some(false) => "rootful",
                                None => "root mode unavailable",
                            };
                            Connection::Online(
                                format!(
                                    "Docker {} · context {} · {}/{} · {root}",
                                    info.docker_version,
                                    info.context_name,
                                    info.os,
                                    info.architecture
                                ),
                                Engine::Local(info.target),
                            )
                        }
                        LocalEngineDiscovery::Blocked(reason) => Connection::Blocked(reason),
                        LocalEngineDiscovery::Unavailable(failure) => show_failure(failure),
                    },
                    (_, Some(host)) => remote_connection(host),
                    _ => Connection::Unavailable(
                        "Host unavailable",
                        "Select a saved SSH host or This PC.".into(),
                    ),
                };
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
    }
}

fn show_failure(failure: ProbeFailure) -> Connection {
    match failure {
        ProbeFailure::CliMissing => Connection::Unavailable(
            "Docker CLI missing",
            "Install the Docker CLI on the selected machine, then refresh.".into(),
        ),
        ProbeFailure::PermissionDenied(_) => Connection::Unavailable(
            "Permission denied",
            "The selected account cannot access the Docker socket.".into(),
        ),
        ProbeFailure::DaemonUnavailable(_) => Connection::Unavailable(
            "Engine unavailable",
            "Start Docker on the selected machine, then refresh.".into(),
        ),
        ProbeFailure::CommandFailed(message) => Connection::Unavailable("Probe failed", message),
    }
}

fn remote_connection(host: SshRemoteHost) -> Connection {
    let probe = || {
        let engine = SshEngine::discover(host)?;
        let info = engine.probe("info", &["--format", "{{json .}}"])?;
        let info = super::parse_json_output(&info).map_err(SshDockerFailure::Docker)?;
        Ok((engine, info))
    };
    match probe() {
        Ok((engine, info)) => {
            let os = info["OSType"].as_str().unwrap_or_default();
            if let Some(reason) = engine_block_reason(os) {
                return Connection::Blocked(reason.into());
            }
            let root =
                info["SecurityOptions"]
                    .as_array()
                    .map_or("root mode unavailable", |options| {
                        if options
                            .iter()
                            .filter_map(serde_json::Value::as_str)
                            .any(|value| value.contains("rootless"))
                        {
                            "rootless"
                        } else {
                            "rootful"
                        }
                    });
            Connection::Online(
                format!(
                    "Docker {} · {} · {os}/{} · {root}",
                    info["ServerVersion"].as_str().unwrap_or("unknown"),
                    engine.endpoint.context(),
                    info["Architecture"].as_str().unwrap_or("unknown"),
                ),
                Engine::Remote(engine),
            )
        }
        Err(SshDockerFailure::Docker(failure)) => show_failure(failure),
        Err(SshDockerFailure::Transport(message)) => {
            Connection::Unavailable("SSH unavailable", message)
        }
    }
}
