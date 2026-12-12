//! Render the selected resource tab against the verified engine.

use super::header::target_label;
use super::*;
use crate::docker::ui_kit;

impl DockerPage {
    pub(super) fn render_workspace(
        &mut self,
        ui: &mut Ui,
        selected: &str,
        host: Option<&SshRemoteHost>,
        event_state: EventState,
    ) {
        let p = theme(ui);
        let stale = !event_state.reachable;
        if let Some(Connection::Online(_, engine)) = &self.connection {
            ui.add_space(3.0);
            let available = ui.available_width();
            let tab_width = if available >= 790.0 {
                ((available - 14.0) * 0.5 - 2.0).min(550.0)
            } else {
                available.min(550.0)
            };
            let tabs = ui_kit::column(ui, tab_width, 0.0, |ui| {
                Frame::none()
                    .fill(p.bg_input)
                    .rounding(9.0)
                    .inner_margin(3.0)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        ui.spacing_mut().button_padding.x = 6.0;
                        let width = (ui.available_width() - 13.0).max(0.0) / VIEWS.len() as f32;
                        ui.horizontal_wrapped(|ui| {
                            for view in VIEWS {
                                let label = match view {
                                    View::Containers => "Containers",
                                    View::Images => "Images",
                                    View::Builds => "Builds",
                                    View::Compose => "Compose",
                                    View::Volumes => "Volumes",
                                    View::Networks => "Networks",
                                    View::Jobs => "Jobs",
                                };
                                let active = self.view == *view;
                                let color = if active {
                                    p.accent_text
                                } else {
                                    p.text_secondary
                                };
                                let button = egui::Button::new(RichText::new(label).color(color))
                                    .fill(if active {
                                        p.accent
                                    } else {
                                        egui::Color32::TRANSPARENT
                                    })
                                    .stroke(egui::Stroke::NONE)
                                    .rounding(8.0)
                                    .selected(active)
                                    .min_size(egui::vec2(width, ui.spacing().interact_size.y));
                                if ui.add(focus_button(button)).clicked() {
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
                    })
                    .response
                    .rect
            });
            if stale {
                self.jobs_view.disconnected();
            } else if self.view != View::Jobs {
                self.jobs_view.pause_reads();
            }
            if self.view != View::Containers {
                self.containers.pause_reads();
            }
            if self.view != View::Images {
                self.images.pause_reads();
            }
            if self.view != View::Volumes {
                self.volumes.pause_reads();
            }
            if self.view != View::Networks {
                self.networks.pause_reads();
            }
            if self.view != View::Compose {
                self.compose.pause_reads();
            }
            ui.add_space(3.0);
            use super::super::events::Inventory;
            let name = host.map(target_label).unwrap_or_else(|| "This PC".into());
            let engine_name = format!("{name} · {}", engine.target().context());
            for (job, last_state) in &mut self.creation_jobs {
                let snapshot = job.snapshot();
                if snapshot.target != engine.job_target() {
                    continue;
                }
                if !matches!(
                    snapshot.state,
                    super::super::jobs::JobState::Queued | super::super::jobs::JobState::Running
                ) && snapshot.state != *last_state
                {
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
                ui.label(
                    super::super::containers::dialog_create_container::job_message(
                        job.snapshot().state,
                    ),
                );
            }
            if let Some(job) = self
                .create
                .render(ui, engine, &engine_name, &mut self.jobs, stale)
            {
                self.creation_jobs
                    .push((job, super::super::jobs::JobState::Queued));
            }
            ui.add_enabled_ui(self.probe_failure.is_none(), |ui| match self.view {
                View::Containers => {
                    self.containers.render(
                        ui,
                        engine,
                        event_state.revision(Inventory::Containers),
                        &mut self.lifecycle,
                        &mut self.jobs,
                        &engine_name,
                        stale,
                        Some(tabs),
                    );
                }
                View::Images => {
                    if self
                        .image_actions
                        .render(ui, engine, &engine_name, &mut self.jobs, stale)
                    {
                        self.images.invalidate();
                    }
                    self.images.render(
                        ui,
                        engine,
                        event_state.revision(Inventory::Images),
                        &mut self.image_actions,
                        stale,
                        Some(tabs),
                    );
                    if let Some((id, label)) = self.image_actions.take_create_request() {
                        self.image_actions.close_review();
                        self.images.pause_reads();
                        self.view = View::Containers;
                        self.create = super::super::create::Create::from_image(id, label);
                        ui.ctx().request_repaint();
                    }
                }
                View::Builds => {
                    self.builds
                        .render(ui, engine, &engine_name, &mut self.jobs, stale, Some(tabs))
                }
                View::Compose => self.compose.render(
                    ui,
                    engine,
                    &engine_name,
                    event_state.revision(Inventory::Compose),
                    &mut self.jobs,
                    stale,
                    Some(tabs),
                ),
                View::Volumes => {
                    if let Some(id) = self.volumes.render(
                        ui,
                        engine,
                        &engine_name,
                        event_state.revision(Inventory::Volumes),
                        &mut self.jobs,
                        stale,
                        Some(tabs),
                    ) {
                        self.volumes.close_form();
                        self.volumes.pause_reads();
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
                        event_state.revision(Inventory::Networks),
                        &mut self.jobs,
                        stale,
                        Some(tabs),
                    ) {
                        self.networks.close_form();
                        self.networks.pause_reads();
                        self.view = View::Containers;
                        self.lifecycle.clear_review();
                        self.containers.view_container(ui, engine, id);
                        ui.ctx().request_repaint();
                    }
                }
                View::Jobs => {
                    if !stale {
                        self.jobs_view.reconcile(ui, &self.jobs, engine, event_state.connections);
                    }
                    let machine = super::super::jobs::JobTarget::machine_name(host);
                    if let Some(id) = self.jobs_view.render(
                        ui,
                        &mut self.jobs,
                        (!stale).then_some(engine),
                        Some(&machine),
                        &self.builds,
                        Some(tabs),
                    ) {
                        if self.builds.open_rebuild(id, &engine.job_target()) {
                            self.jobs_view.pause_reads();
                            self.view = View::Builds;
                            ui.ctx().request_repaint();
                        }
                    }
                }
            });
            self.maintenance
                .render(ui, engine, &engine_name, stale, &mut self.jobs);
        } else {
            self.jobs_view.disconnected();
            ui.add_space(8.0);
            if ui
                .selectable_label(self.view == View::Jobs, "Jobs")
                .clicked()
            {
                self.view = View::Jobs;
            }
            if self.view == View::Jobs {
                let machine = (host.is_some() || selected == "local")
                    .then(|| super::super::jobs::JobTarget::machine_name(host));
                self.jobs_view.render(
                    ui,
                    &mut self.jobs,
                    None,
                    machine.as_deref(),
                    &self.builds,
                    None,
                );
            }
        }
    }
}
