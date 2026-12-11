//! Draw the Docker status header, target picker, and target-specific actions.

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
        hosts: &[SshRemoteHost],
        event_state: EventState,
    ) -> Option<String> {
        let p = theme(ui);
        let stale = !event_state.reachable;
        let mut next = selected.to_owned();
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
                    Some(Connection::SudoPassword(_)) => ("Sudo required", p.warning),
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
                        super::super::containers::chip(ui, &format!("●  {label}"), color);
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
            && ui.add_enabled(!stale, primary(ui, &format!("{}  New Container", crate::lucide::PLUS)))
                .on_disabled_hover_text("Wait for the engine connection.").clicked()
        {
            self.create.open = true;
        }
        if self.view == View::Images
            && matches!(&self.connection, Some(Connection::Online(..)))
            && ui.add_enabled(!stale, primary(ui, &format!("{}  Pull Image", crate::lucide::PLUS)))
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
            && ui.add_enabled(!stale, primary(ui, &format!("{}  New Build", crate::lucide::PLUS)))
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
                            if create {
                                egui::Button::new(label)
                            } else {
                                primary(ui, label)
                            },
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

    fn sudo_dialog(&mut self, ui: &Ui, selected: &str, host: Option<&SshRemoteHost>) {
        let Some(Connection::SudoPassword(message)) = &self.connection else {
            return;
        };
        let mut submit = false;
        let mut cancel = false;
        dialog(ui.ctx(), "docker-sudo", "Docker sudo password")
            .default_width(390.0)
            .show(ui.ctx(), |ui| {
                dialog_style(ui);
                ui.strong(host.map_or("This PC", |host| &host.name));
                ui.label(message);
                let password = ui.add(
                    egui::TextEdit::singleline(&mut *self.sudo_input)
                        .password(true)
                        .hint_text("Sudo password")
                        .desired_width(360.0),
                );
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), password.id) {
                    state.clear_undoer();
                    state.store(ui.ctx(), password.id);
                }
                let valid = !self.sudo_input.is_empty()
                    && !self.sudo_input.contains(['\n', '\r', '\0']);
                ui.horizontal(|ui| {
                    cancel = ui.button("Cancel").clicked();
                    submit = ui.add_enabled(valid, primary(ui, "Continue")).clicked()
                        || (valid && password.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)));
                });
            });
        if cancel {
            self.sudo_input.zeroize();
            self.sudo_prompt = false;
        } else if submit {
            if let Some(secret) = Secret::new(std::mem::take(&mut self.sudo_input)) {
                self.sudo_passwords.insert(self.target.clone(), secret);
                self.refresh(ui, selected, host);
            }
        }
    }
}
