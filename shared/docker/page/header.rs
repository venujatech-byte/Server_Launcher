//! Draw the Docker status header, engine menu, and target-specific actions.

use super::*;

pub(super) fn target_label(host: &SshRemoteHost) -> String {
    format!("{} · SSH", host.name)
}

impl DockerPage {
    pub(super) fn render_header(
        &mut self,
        ui: &mut Ui,
        selected: &str,
        host: Option<&SshRemoteHost>,
        event_state: EventState,
    ) -> bool {
        let p = theme(ui);
        let stale = !event_state.reachable;
        let supports_service = (host.is_some() || cfg!(target_os = "linux"))
            && match &self.connection {
                Some(Connection::Online(_, engine)) => matches!(
                    engine.target().context(),
                    "unix:///var/run/docker.sock" | "unix:///run/docker.sock"
                ),
                Some(Connection::Unavailable("Engine unavailable", _)) => true,
                _ => false,
            };
        let metadata = match &self.connection {
            Some(Connection::Online(meta, _)) => Some(match (stale, self.verified_at) {
                (true, Some(when)) => format!("{meta} · stale, verified {}s ago", when.elapsed().as_secs()),
                _ => meta.clone(),
            }),
            _ => None,
        };
        Frame::none()
            .inner_margin(egui::Margin::symmetric(0.0, 4.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (label, color) = match &self.connection {
                    Some(Connection::Online(..)) if stale => (
                        self.probe_failure.as_ref().map_or("Reconnecting", |(label, _)| *label),
                        p.warning,
                    ),
                    Some(Connection::Online(..)) if !event_state.live => ("Waiting for live updates", p.text_muted),
                    Some(Connection::Online(..)) => ("Engine online", p.success),
                    Some(Connection::Blocked(_)) => ("Blocked", p.warning),
                    Some(Connection::SocketDenied) => ("Permission denied", p.danger),
                    Some(Connection::CliMissing) => ("Docker CLI missing", p.warning),
                    Some(Connection::SudoPassword(_)) => ("Sudo required", p.warning),
                    Some(Connection::Unavailable(label, _)) => (*label, p.danger),
                    None => ("Checking engine", p.text_muted),
                };
                let inline_metadata = ui.available_width() >= 620.0;
                let identity = |ui: &mut Ui, page: &mut Self| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Docker")
                                .text_style(egui::TextStyle::Heading)
                                .strong()
                                .color(p.text_primary),
                        );
                        super::super::containers::chip(ui, &format!("●  {label}"), color);
                        ui.menu_button("⋯", |ui| {
                            if ui.add_enabled(supports_service, egui::Button::new(format!(
                                "{}  Restart Docker", crate::lucide::REFRESH_CW,
                            )))
                            .on_disabled_hover_text("Requires the system Docker service on a Linux host.")
                            .clicked() {
                                page.restart_confirm = true;
                                ui.close_menu();
                            }
                            if let Some(Connection::Online(_, engine)) = &page.connection {
                                if ui.add_enabled(!stale, egui::Button::new("Disk Usage & Maintenance"))
                                    .on_disabled_hover_text("Wait for the engine connection.")
                                    .clicked() {
                                    page.maintenance.open(ui, engine);
                                    ui.close_menu();
                                }
                            }
                        }).response.on_hover_text("Docker controls");
                        if let Some(meta) = &metadata {
                            if inline_metadata {
                                let caption = if event_state.live && !stale {
                                    format!("{meta} · Live updates on")
                                } else {
                                    meta.clone()
                                };
                                if ui.available_width() >= 24.0 {
                                    ui.add(
                                        egui::Label::new(RichText::new(&caption).small().color(p.text_muted))
                                            .truncate(),
                                    )
                                    .on_hover_text(caption);
                                }
                            } else {
                                ui.label(RichText::new(meta).small().color(p.text_muted));
                                if event_state.live && !stale {
                                    ui.label(RichText::new("Live updates on").small().color(p.text_muted));
                                }
                            }
                        }
                    });
                };
                let width = ui.available_width();
                if width >= 620.0 {
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(width - 245.0, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| identity(ui, self),
                        );
                        // Top-align actions even when the header has the full panel height.
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                            egui::Layout::right_to_left(egui::Align::Min).with_main_wrap(true),
                            |ui| self.header_actions(ui, selected, host, stale),
                        );
                    });
                } else {
                    identity(ui, self);
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                        egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
                        |ui| self.header_actions(ui, selected, host, stale),
                    );
                }
                match &self.connection {
                    Some(Connection::Online(..)) => {
                        if let Some((_, message)) = &self.probe_failure {
                            ui.colored_label(p.warning, message);
                        }
                    }
                    Some(Connection::Unavailable(_, message) | Connection::Blocked(message)) => {
                        ui.label(RichText::new(message).color(p.text_primary));
                    }
                    Some(Connection::SocketDenied) => {
                        ui.label("The selected account cannot access the Docker socket.");
                    }
                    Some(Connection::CliMissing) => {}
                    Some(Connection::SudoPassword(_)) => {
                        if ui.button(if cfg!(target_os = "linux") && selected == "local" { "Grant sudo" } else { "Enter sudo password" }).clicked() {
                            self.sudo_prompt = true;
                        }
                    }
                    None => {
                        ui.spinner();
                    }
                }
            });
        if self.sudo_prompt {
            self.sudo_dialog(ui, selected, host);
        }
        self.restart_dialog(ui, host, supports_service)
    }

    fn needs_reconnect(&self, stale: bool) -> bool {
        if stale || self.probe_failure.is_some() || !matches!(self.connection, Some(Connection::Online(..))) {
            return true;
        }
        // A list read can time out before the event stream detects the lost connection.
        matches!(self.connection, Some(Connection::Online(_, Engine::Remote(_)))) && match self.view {
            View::Containers => self.containers.inventory_error.is_some(),
            View::Images => self.images.error.is_some(),
            View::Compose => self.compose.list_error.is_some(),
            View::Volumes => self.volumes.list_error.is_some(),
            View::Networks => self.networks.error.is_some(),
            View::Builds | View::Jobs => false,
        }
    }

    fn refresh_blocker(&self, reconnect: bool) -> Option<&'static str> {
        if self.pending.is_some() {
            Some("An engine check is already running.")
        } else if !reconnect && matches!(self.view, View::Builds | View::Jobs) {
            Some("Builds and jobs update automatically from the local queue.")
        } else {
            None
        }
    }

    fn header_actions(
        &mut self,
        ui: &mut Ui,
        selected: &str,
        host: Option<&SshRemoteHost>,
        stale: bool,
    ) {
        let p = theme(ui);
        if let Some(Connection::Online(_, engine)) = &self.connection {
            const WAIT: &str = "Wait for the engine connection.";
            let create = |ui: &mut Ui, label: &str| {
                let label = format!("{}  {label}", crate::lucide::PLUS);
                ui.add_enabled(!stale, focus_button(primary(ui, &label)))
                    .on_disabled_hover_text(WAIT).clicked()
            };
            let secondary = |ui: &mut Ui, label: &str| {
                ui.add_enabled(!stale, egui::Button::new(label))
                    .on_disabled_hover_text(WAIT).clicked()
            };
            match self.view {
                View::Containers => {
                    if create(ui, "New Container") { self.create.open = true; }
                }
                View::Images => {
                    if create(ui, "Pull Image") { self.image_actions.open_pull(); }
                    if secondary(ui, "Import Image") { self.image_actions.open_import(); }
                }
                View::Builds => {
                    if create(ui, "New Build") { self.builds.open = true; }
                }
                View::Compose => {
                    let ready = self.compose.available(engine);
                    let reason = if stale { WAIT } else {
                        "Docker Compose must be available on the selected machine."
                    };
                    for (label, new) in [("Open Project", false), ("New", true)] {
                        let button = if new { egui::Button::new(label) } else { primary(ui, label) };
                        if ui.add_enabled(ready && !stale, focus_button(button))
                            .on_disabled_hover_text(reason).clicked()
                        {
                            self.compose.open_editor(new);
                        }
                    }
                }
                View::Volumes => {
                    if create(ui, "Create Volume") { self.volumes.open_create(engine); }
                }
                View::Networks => {
                    if create(ui, "Create Network") { self.networks.open_create(engine); }
                }
                View::Jobs => {
                    if secondary(ui, "Disk Usage") { self.maintenance.open(ui, engine); }
                }
            }
        }
        let button = egui::Button::new(RichText::new(format!("{}  Refresh", crate::lucide::REFRESH_CW)).color(p.text_primary))
            .fill(p.bg_button)
            .stroke(egui::Stroke::NONE)
            .rounding(100.0);
        let reconnect = self.needs_reconnect(stale);
        let reason = self.refresh_blocker(reconnect);
        if ui
            .add_enabled(reason.is_none(), focus_button(button))
            .on_disabled_hover_text(reason.unwrap_or_default())
            .clicked()
        {
            self.ssh_refresh = host.map(|host| host.id.clone());
            if reconnect {
                if let Some(host) = host {
                    self.reconnect_ssh(host);
                }
                self.refresh(ui, selected, host);
            } else {
                match self.view {
                    View::Containers => self.containers.invalidate(),
                    View::Images => self.images.invalidate(),
                    View::Compose => self.compose.invalidate(),
                    View::Volumes => self.volumes.invalidate(),
                    View::Networks => self.networks.invalidate(),
                    // Builds and Jobs read the in-memory queue on every render.
                    View::Builds | View::Jobs => {}
                }
                ui.ctx().request_repaint();
            }
        }
    }
}

#[test]
fn queue_views_only_offer_refresh_for_engine_recovery() {
    let mut page = DockerPage::default();
    assert!(page.refresh_blocker(false).is_none());
    for view in [View::Builds, View::Jobs] {
        page.view = view;
        assert!(page.refresh_blocker(false).is_some());
        assert!(page.refresh_blocker(true).is_none());
    }
}
