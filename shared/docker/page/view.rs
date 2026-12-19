//! Render the Docker workspace and dispatch verified connection results.

use super::*;
use std::sync::mpsc::TryRecvError;

impl DockerPage {
    pub fn render(
        &mut self,
        ui: &mut Ui,
        selected: &str,
        hosts: &[SshRemoteHost],
    ) -> bool {
        self.hidden = false;
        let ctx = ui.ctx().clone();
        self.jobs.wake_on_change(move || ctx.request_repaint());
        match_widgets(ui);
        let p = theme(ui);
        let host = hosts.iter().find(|host| host.id == selected);
        let identity = host
            .map(crate::docker::ssh_engine::profile_binding)
            .unwrap_or_else(|| selected.into());
        if self.target != identity {
            self.switch_inventory(identity);
            self.recheck = true;
        }
        if self.recheck {
            self.refresh(ui, selected, host);
        }
        if let Some(pending) = &self.pending {
            match pending.result.try_recv() {
                Ok((connection, needs_sudo)) => {
                    let preference_key = host.map_or_else(|| selected.into(), crate::ssh_credentials::binding);
                    self.sudo_hosts_changed |= if needs_sudo {
                        self.sudo_hosts.insert(preference_key.clone())
                    } else {
                        self.sudo_hosts.remove(&preference_key)
                    };
                    if matches!(connection, Connection::SudoPassword(_)) {
                        self.sudo_passwords.remove(&self.target);
                        if selected == "local" { self.local_polkit = false; }
                        self.sudo_prompt = true;
                    } else if !needs_sudo && matches!(connection, Connection::Online(..)) {
                        self.sudo_passwords.remove(&self.target);
                    }
                    self.apply_connection(connection);
                    self.pending = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.apply_connection(Connection::Unavailable(
                        "Probe failed",
                        "Refresh to try again.".into(),
                    ));
                    self.pending = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }

        if let Some(Connection::Online(_, engine)) = &self.connection {
            if self.events.is_none() && self.pending.is_none() && self.probe_failure.is_none() {
                let ctx = ui.ctx().clone();
                self.events = Some(Events::start(engine.clone(), move || ctx.request_repaint()));
                self.containers.invalidate();
                self.images.invalidate();
                self.compose.invalidate();
                self.volumes.invalidate();
                self.networks.invalidate();
            }
        }
        let event_state = self.events.as_ref().map(Events::state).unwrap_or_default();

        if let Some(Connection::Online(_, engine)) = self.connection.as_ref().filter(|_| self.pending.is_none() && self.probe_failure.is_none()) {
            if let Some(handoff) = self.dockerize_existing.take() {
                if handoff.machine == selected
                    && handoff.binding == host.map(crate::docker::ssh_engine::profile_binding)
                {
                    if let Some(file) = handoff.compose_file {
                        self.view = View::Compose;
                        self.compose.review_folder(engine, handoff.directory, file);
                    } else {
                        self.view = View::Builds;
                        self.builds.open_existing(handoff.directory, handoff.image, handoff.upload);
                    }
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
                    && binding == host.map(crate::docker::ssh_engine::profile_binding)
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
                            self.create = crate::docker::create::Create::from_image(id, tag);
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
        let restart = self.render_header(ui, selected, host, event_state);
        let install_available = self.pending.is_none()
            && (matches!(self.connection, Some(Connection::CliMissing | Connection::Unavailable("Engine unavailable", _)))
                || self.probe_failure.as_ref().is_some_and(|(label, _)| *label == "Engine unavailable")
                || (host.is_some() && matches!(self.connection, Some(Connection::Unavailable("Probe failed", _)))));
        if self.installer.render(ui, &self.target, host, install_available && !self.restart_confirm && !restart) {
            self.recheck = true;
            ui.ctx().request_repaint();
        }
        // The header can start a new probe after we sampled the previous stream.
        let event_state = if self.pending.is_some() { EventState::default() } else { event_state };
        self.render_workspace(ui, selected, host, event_state);
        restart
    }
}
