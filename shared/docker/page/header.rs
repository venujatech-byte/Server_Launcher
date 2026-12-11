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
                                if ui.add_enabled(!stale, egui::Button::new("Disk Usage & Maintenance")).clicked() {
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
                        if ui.button("Enter sudo password").clicked() {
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
        if !self.restart_confirm {
            return false;
        }
        let mut restart = false;
        let mut cancel = false;
        let title = "Restart Docker";
        dialog(ui.ctx(), "docker-restart-service", title)
            .title_bar(false)
            .default_height(0.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .frame(Frame::window(&ui.ctx().style()).fill(p.bg_card).rounding(12.0).inner_margin(12.0))
            .show(ui.ctx(), |ui| {
                match_widgets(ui);
                ui.set_width(widgets::form_width(ui.ctx(), 320.0));
                ui.horizontal(|ui| {
                    ui.colored_label(p.warning, crate::lucide::REFRESH_CW);
                    ui.label(RichText::new(title).heading().strong());
                });
                ui.label("Restarting the Docker service may interrupt running containers on this machine.");
                let target = host.map(target_label).unwrap_or_else(|| "This PC".to_owned());
                code(ui, &format!("{target}\nsystemctl restart docker.service"));
                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    restart = ui.add_enabled(supports_service, focus_button(primary(ui, "Restart Docker").rounding(6.0))).clicked();
                    cancel = ui.button("Cancel").clicked();
                });
                cancel |= ui.input(|input| input.key_pressed(egui::Key::Escape));
            });
        self.restart_confirm = !(cancel || restart);
        restart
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
            && ui.add_enabled(!stale, focus_button(primary(ui, &format!("{}  New Container", crate::lucide::PLUS))))
                .on_disabled_hover_text("Wait for the engine connection.").clicked()
        {
            self.create.open = true;
        }
        if self.view == View::Images
            && matches!(&self.connection, Some(Connection::Online(..)))
            && ui.add_enabled(!stale, focus_button(primary(ui, &format!("{}  Pull Image", crate::lucide::PLUS))))
                .on_disabled_hover_text("Wait for the engine connection.").clicked()
        {
            self.image_actions.open_pull();
        }
        if self.view == View::Images
            && matches!(&self.connection, Some(Connection::Online(..)))
            && ui.add_enabled(!stale, egui::Button::new("Import Image"))
                .on_disabled_hover_text("Wait for the engine connection.").clicked()
        {
            self.image_actions.open_import();
        }
        if self.view == View::Builds
            && matches!(&self.connection, Some(Connection::Online(..)))
            && ui.add_enabled(!stale, focus_button(primary(ui, &format!("{}  New Build", crate::lucide::PLUS))))
                .on_disabled_hover_text("Wait for the engine connection.").clicked()
        {
            self.builds.open = true;
        }
        if self.view == View::Compose {
            if let Some(Connection::Online(_, engine)) = &self.connection {
                let ready = self.compose.available(engine);
                for (label, create) in [("Open Project", false), ("New", true)] {
                    if ui
                        .add_enabled(
                            ready && !stale,
                            focus_button(if create {
                                egui::Button::new(label)
                            } else {
                                primary(ui, label)
                            }),
                        )
                        .on_disabled_hover_text(
                            if stale { "Wait for the engine connection." } else {
                                "Docker Compose must be available on the selected machine."
                            },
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
                    .add_enabled(!stale, focus_button(primary(ui, &format!("{}  Create Volume", crate::lucide::PLUS))))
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
                    .add_enabled(!stale, focus_button(primary(ui, &format!("{}  Create Network", crate::lucide::PLUS))))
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
            .rounding(100.0);
        if ui
            .add_enabled(self.pending.is_none(), focus_button(button))
            .on_disabled_hover_text("An engine check is already running.")
            .clicked()
        {
            if stale || self.probe_failure.is_some() || !matches!(self.connection, Some(Connection::Online(..))) {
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
