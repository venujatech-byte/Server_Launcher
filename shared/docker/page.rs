use super::{
    discover_local_engine, engine_block_reason, events::Events, Engine, LocalEngineDiscovery,
    ProbeFailure, SshDockerFailure, SshEngine,
};
use crate::config::SshRemoteHost;
use egui::{ComboBox, Frame, RichText, Ui};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub fn set_theme(ctx: &egui::Context, palette: &crate::theme::ThemePalette) {
    let mut palette = palette.clone();
    if palette.bg_main == crate::theme::ThemeMode::default().palette().bg_main {
        // Vivid SVG surfaces for the default theme. Preserve the user's accent.
        let rgb = egui::Color32::from_rgb;
        palette.bg_card = rgb(21, 25, 41);
        palette.bg_subtle = rgb(26, 31, 49);
        palette.bg_input = rgb(11, 14, 23);
        palette.bg_button = rgb(38, 44, 61);
        palette.terminal_bg = palette.bg_input;
        palette.bg_card_active = palette.bg_card.lerp_to_gamma(palette.accent, 0.30);
        palette.text_muted = rgb(143, 152, 179);
        palette.success = rgb(46, 225, 154);
    }
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("docker-theme"), palette));
}

pub(super) fn theme(ui: &Ui) -> crate::theme::ThemePalette {
    theme_for(ui.ctx())
}

pub(super) fn theme_for(ctx: &egui::Context) -> crate::theme::ThemePalette {
    ctx.data(|data| data.get_temp(egui::Id::new("docker-theme")))
        .unwrap_or_else(|| crate::theme::ThemeMode::default().palette())
}

pub(super) fn primary<'a>(ui: &Ui, label: &'a str) -> egui::Button<'a> {
    let p = theme(ui);
    egui::Button::new(RichText::new(label).strong().color(p.accent_text))
        .fill(p.accent)
        .stroke(egui::Stroke::NONE)
        .rounding(8.0)
}

pub(super) fn match_widgets(ui: &mut Ui) {
    let p = theme(ui);
    let style = ui.style_mut();
    for (text_style, size) in [
        (egui::TextStyle::Heading, 17.0),
        (egui::TextStyle::Body, 12.5),
        (egui::TextStyle::Button, 12.0),
        (egui::TextStyle::Monospace, 11.5),
    ] {
        if let Some(font) = style.text_styles.get_mut(&text_style) {
            font.size = size;
        }
    }
    style.spacing.item_spacing = egui::vec2(6.0, 4.0);
    style.spacing.button_padding = egui::vec2(8.0, 3.0);
    style.spacing.interact_size.y = 22.0;
    style.spacing.icon_width = 12.0;
    style.spacing.icon_width_inner = 7.0;
    style.visuals.extreme_bg_color = p.bg_input;
    style.visuals.selection.bg_fill = p.accent;
    style.visuals.selection.stroke = egui::Stroke::new(1.0_f32, p.accent_text);
    let widgets = &mut style.visuals.widgets;
    widgets.noninteractive.weak_bg_fill = p.bg_button;
    widgets.noninteractive.bg_stroke =
        egui::Stroke::new(1.0_f32, p.bg_card.lerp_to_gamma(p.text_muted, 0.18));
    widgets.inactive.bg_fill = p.bg_button;
    widgets.inactive.weak_bg_fill = p.bg_button;
    widgets.hovered.bg_fill = p.bg_button_hover;
    widgets.hovered.weak_bg_fill = p.bg_button_hover;
    widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, p.accent);
}

pub(super) fn filter<T: PartialEq>(ui: &mut Ui, value: &mut T, option: T, label: &str) {
    let p = theme(ui);
    let active = *value == option;
    let (fill, color) = if active {
        (p.accent, p.accent_text)
    } else {
        (p.bg_button, p.text_secondary)
    };
    if ui
        .add(
            egui::Button::new(RichText::new(label).color(color))
                .fill(fill)
                .stroke(egui::Stroke::NONE)
                .rounding(100.0)
                .selected(active),
        )
        .clicked()
    {
        *value = option;
    }
}

pub(super) fn search(ui: &mut Ui, query: &mut String, hint: &str) {
    let width = (ui.available_width() * 0.55).clamp(110.0, 345.0);
    ui.add(
        egui::TextEdit::singleline(query)
            .hint_text(format!("{}  {hint}", crate::lucide::SEARCH))
            .desired_width(width)
            .min_size(egui::vec2(0.0, ui.spacing().interact_size.y)),
    );
}

pub(super) fn tile(ui: &mut Ui, label: &str, value: &str) {
    let p = theme(ui);
    Frame::none()
        .fill(p.bg_subtle)
        .rounding(8.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(label).small().color(p.text_muted));
            ui.add(egui::Label::new(value).truncate()).on_hover_text(value);
        });
}

pub(super) fn column<R>(
    ui: &mut Ui,
    width: f32,
    height: f32,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(width);
            contents(ui)
        },
    ).inner
}

pub(super) fn table_label(ui: &mut Ui, width: f32, label: egui::Label) -> egui::Response {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 20.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_width(width);
            ui.add(label.truncate())
        },
    ).inner
}

pub(super) fn table_header(ui: &mut Ui, columns: &[(&str, f32)]) {
    ui.scope(|ui| {
        ui.style_mut().override_text_style = Some(egui::TextStyle::Small);
        let p = theme(ui);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            for &(label, width) in columns {
                super::containers::cell(ui, label, width, p.text_muted);
            }
        });
    });
    ui.add(egui::Separator::default().spacing(2.0));
}

pub(super) fn code(ui: &mut Ui, contents: &str) {
    let p = theme(ui);
    Frame::none()
        .fill(p.terminal_bg)
        .rounding(8.0)
        .inner_margin(9.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.add(
                egui::Label::new(RichText::new(contents).monospace().color(p.log_stdout))
                    .wrap()
                    .selectable(true),
            );
        });
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) enum Pane {
    List,
    Detail,
}

pub(super) fn resource_panes(ui: &mut Ui, mut show: impl FnMut(&mut Ui, Pane)) {
    let available = ui.available_size();
    let minimum = if available.x < 790.0 { 560.0 } else { 350.0 };
    if available.y < minimum {
        egui::ScrollArea::vertical()
            .id_salt("docker-compact-workspace")
            .show(ui, |ui| {
                draw_panes(
                    ui,
                    egui::vec2(ui.available_width(), minimum),
                    &mut show,
                );
            });
    } else {
        draw_panes(ui, available, &mut show);
    }
}

fn draw_panes(ui: &mut Ui, size: egui::Vec2, show: &mut impl FnMut(&mut Ui, Pane)) {
    let (area, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let gap = 14.0;
    let (list, detail) = if size.x >= 790.0 {
        let split = area.left() + (size.x - gap) * 0.55;
        (
            egui::Rect::from_min_max(area.min, egui::pos2(split, area.bottom())),
            egui::Rect::from_min_max(egui::pos2(split + gap, area.top()), area.max),
        )
    } else {
        let split = area.top() + (size.y - gap) * 0.45;
        (
            egui::Rect::from_min_max(area.min, egui::pos2(area.right(), split)),
            egui::Rect::from_min_max(egui::pos2(area.left(), split + gap), area.max),
        )
    };
    for (pane, rect) in [(Pane::List, list), (Pane::Detail, detail)] {
        ui.painter().rect_filled(rect, 12.0, theme(ui).bg_card);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(pane)
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(ui.clip_rect().intersect(rect));
        show(&mut child, pane);
    }
}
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
    dockerize_existing: Option<ExistingBuildHandoff>,
}

pub(super) struct ExistingBuildHandoff {
    pub(super) machine: String,
    pub(super) binding: Option<String>,
    pub(super) directory: String,
    pub(super) image: String,
    pub(super) upload: bool,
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

    pub(super) fn queue_existing_build(&mut self, handoff: ExistingBuildHandoff) {
        self.dockerize_existing = Some(handoff);
        self.target.clear();
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        selected: &str,
        hosts: &[SshRemoteHost],
    ) -> Option<String> {
        match_widgets(ui);
        let p = theme(ui);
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
            if let Some(handoff) = self.dockerize_existing.take() {
                if handoff.machine == selected
                    && handoff.binding == host.map(crate::ssh_credentials::binding)
                {
                    self.view = View::Builds;
                    self.builds
                        .open_existing(handoff.directory, handoff.image, handoff.upload);
                } else {
                    ui.colored_label(
                        p.warning,
                        "The build machine changed. Reopen Dockerize to review the project.",
                    );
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
                        p.warning,
                        "The selected engine changed since the build. Image action canceled.",
                    );
                }
            }
        }
        let target_label = |host: &SshRemoteHost| format!("{} · SSH", host.name);
        let mut next = selected.to_owned();
        let metadata = match &self.connection {
            Some(Connection::Online(meta, _)) => Some(meta.clone()),
            _ => None,
        };
        Frame::none()
            .inner_margin(egui::Margin::symmetric(0.0, 4.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (label, color) = match &self.connection {
                    Some(Connection::Online(..)) if stale => {
                        ("Live updates unavailable", p.warning)
                    }
                    Some(Connection::Online(..)) => ("Engine online", p.success),
                    Some(Connection::Blocked(_)) => ("Blocked", p.warning),
                    Some(Connection::Unavailable(label, _)) => (*label, p.danger),
                    None => ("Checking engine", p.text_muted),
                };
                let mut identity = |ui: &mut Ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Docker")
                                .text_style(egui::TextStyle::Heading)
                                .strong()
                                .color(p.text_primary),
                        );
                        super::containers::chip(ui, &format!("●  {label}"), color);
                        ui.scope(|ui| {
                            ui.visuals_mut().widgets.inactive.bg_fill = p.bg_button;
                            ComboBox::from_id_salt("docker-target")
                                .width(112.0)
                                .truncate()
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
                        if let Some(meta) = &metadata {
                            ui.label(RichText::new(meta).small().color(p.text_muted));
                        }
                    });
                };
                let width = ui.available_width();
                if width >= 620.0 {
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(width - 245.0, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            &mut identity,
                        );
                        // Top-align actions even when the header has the full panel height.
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                            egui::Layout::right_to_left(egui::Align::Min).with_main_wrap(true),
                            |ui| self.header_actions(ui, selected, host, stale),
                        );
                    });
                } else {
                    identity(ui);
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                        egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
                        |ui| self.header_actions(ui, selected, host, stale),
                    );
                }
                match &self.connection {
                    Some(Connection::Online(..)) => {}
                    Some(Connection::Unavailable(_, message) | Connection::Blocked(message)) => {
                        ui.label(RichText::new(message).color(p.text_primary));
                    }
                    None => {
                        ui.spinner();
                    }
                }
            });
        if let Some(Connection::Online(_, engine)) = &self.connection {
            ui.add_space(6.0);
            Frame::none()
                .fill(p.bg_card)
                .rounding(10.0)
                .inner_margin(4.0)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for view in VIEWS {
                            let (label, count) = match view {
                                View::Containers => ("Containers", self.containers.count()),
                                View::Images => ("Images", self.images.count()),
                                View::Builds => ("Builds", Some(self.builds.count(engine))),
                                View::Compose => ("Compose", self.compose.count(engine)),
                                View::Volumes => ("Volumes", self.volumes.count(engine)),
                                View::Networks => ("Networks", self.networks.count(engine)),
                                View::Jobs => {
                                    ("Jobs", Some(self.jobs_view.active_count(&self.jobs)))
                                }
                            };
                            let active = self.view == *view;
                            let mut text = egui::text::LayoutJob::default();
                            let color = if active { p.accent_text } else { p.text_secondary };
                            text.append(label, 0.0, egui::TextFormat::simple(
                                egui::TextStyle::Button.resolve(ui.style()), color,
                            ));
                            if let Some(count) = count {
                                text.append(&count.to_string(), 6.0, egui::TextFormat {
                                    background: if active {
                                        color.gamma_multiply(0.18)
                                    } else {
                                        p.bg_button
                                    },
                                    ..egui::TextFormat::simple(
                                        egui::TextStyle::Small.resolve(ui.style()), color,
                                    )
                                });
                            }
                            let fill = if active { p.accent } else { egui::Color32::TRANSPARENT };
                            if ui
                                .add(
                                    egui::Button::new(text)
                                    .fill(fill)
                                    .stroke(egui::Stroke::NONE)
                                    .rounding(8.0)
                                    .selected(active),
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
                });
            ui.add_space(6.0);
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

    fn header_actions(
        &mut self,
        ui: &mut Ui,
        selected: &str,
        host: Option<&SshRemoteHost>,
        stale: bool,
    ) {
        let p = theme(ui);
        if self.view == View::Containers
            && matches!(&self.connection, Some(Connection::Online(..)))
            && ui.add(primary(ui, &format!("{}  New Container", crate::lucide::PLUS))).clicked()
        {
            self.create.open = true;
        }
        if self.view == View::Images
            && matches!(&self.connection, Some(Connection::Online(..)))
            && ui.add(primary(ui, &format!("{}  Pull Image", crate::lucide::PLUS))).clicked()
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
            && ui.add(primary(ui, &format!("{}  New Build", crate::lucide::PLUS))).clicked()
        {
            self.builds.open = true;
        }
        if self.view == View::Compose {
            if let Some(Connection::Online(_, engine)) = &self.connection {
                let ready = self.compose.available(engine);
                for (label, create) in [("Open Project", false), ("New", true)] {
                    if ui
                        .add_enabled(
                            ready,
                            if create {
                                egui::Button::new(label)
                            } else {
                                primary(ui, label)
                            },
                        )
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
                    .add_enabled(!stale, primary(ui, &format!("{}  Create Volume", crate::lucide::PLUS)))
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
                    .add_enabled(!stale, primary(ui, &format!("{}  Create Network", crate::lucide::PLUS)))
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
        let button = egui::Button::new(RichText::new(format!("{}  Refresh", crate::lucide::REFRESH_CW)).color(p.text_primary))
            .fill(p.bg_button)
            .stroke(egui::Stroke::NONE)
            .rounding(8.0);
        if ui
            .add_enabled(self.pending.is_none(), button)
            .on_disabled_hover_text("An engine check is already running.")
            .clicked()
        {
            self.refresh(ui, selected, host);
        }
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

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn ssh_permission_error_and_refresh_stay_at_the_top() {
        let host: SshRemoteHost = serde_json::from_value(serde_json::json!({
            "id": "cloud",
            "name": "Google cloud",
            "host": "example.invalid"
        }))
        .unwrap();
        let ctx = egui::Context::default();
        let mut page = DockerPage {
            target: crate::ssh_credentials::binding(&host),
            connection: Some(show_failure(ProbeFailure::PermissionDenied(String::new()))),
            ..Default::default()
        };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1301.0, 646.0),
            )),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                page.render(ui, &host.id, std::slice::from_ref(&host));
            });
        });
        let text_rect = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.galley.rect.translate(text.pos.to_vec2()))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label}"))
        };
        let title = text_rect("Docker");
        let refresh = text_rect(&format!("{}  Refresh", crate::lucide::REFRESH_CW));
        let message = text_rect("The selected account cannot access the Docker socket.");
        assert!((refresh.top() - title.top()).abs() < 12.0);
        assert!(refresh.left() > 1200.0);
        assert!(message.top() >= refresh.bottom() && message.top() < title.top() + 70.0);
    }

    #[test]
    fn table_columns_stay_fixed_for_different_label_lengths() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut positions = Vec::new();
                for name in ["db", "long-project-name"] {
                    ui.horizontal(|ui| {
                        column(ui, 180.0, 0.0, |ui| { ui.label(name); });
                        positions.push(table_label(ui, 100.0, egui::Label::new("Running")).rect.left());
                    });
                }
                assert_eq!(positions[0], positions[1]);
            });
        });
    }

    #[test]
    fn resource_panes_stay_inside_the_workspace_and_stack_when_narrow() {
        for (width, wide) in [(460.0, false), (1301.0, true)] {
            let ctx = egui::Context::default();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 646.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let bounds = ui.available_rect_before_wrap();
                    let mut list_rect = egui::Rect::NOTHING;
                    resource_panes(ui, |pane_ui, pane| {
                        let clip = pane_ui.clip_rect();
                        assert!(bounds.contains_rect(clip));
                        assert!(!pane_ui.layout().is_horizontal());
                        let initial_height = pane_ui.available_height();
                        pane_ui.label("Resource controls");
                        assert!(pane_ui.available_height() < initial_height);
                        match pane {
                            Pane::List => list_rect = clip,
                            Pane::Detail if wide => assert!(list_rect.right() < clip.left()),
                            Pane::Detail => assert!(list_rect.bottom() < clip.top()),
                        }
                    });
                });
            });
        }
    }
}
