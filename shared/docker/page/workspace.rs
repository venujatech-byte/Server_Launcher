//! Render the selected resource tab against the verified engine.

use super::*;
use super::header::target_label;

impl DockerPage {
    pub(super) fn render_workspace(
        &mut self,
        ui: &mut Ui,
        host: Option<&SshRemoteHost>,
        event_state: EventState,
    ) {
        let p = theme(ui);
        let stale = !event_state.reachable;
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
            use super::super::events::Inventory;
            let name = host.map(target_label).unwrap_or_else(|| "This PC".into());
            let engine_name = format!("{name} · {}", engine.target().context());
            for (job, last_state) in &mut self.creation_jobs {
                let snapshot = job.snapshot();
                if snapshot.target != engine.job_target() {
                    continue;
                }
                if matches!(
                    snapshot.state,
                    super::super::jobs::JobState::Queued | super::super::jobs::JobState::Running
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
                ui.label(super::super::create::job_message(job.snapshot().state));
            }
            if let Some(job) = self
                .create
                .render(ui, engine, &engine_name, &mut self.jobs, stale)
            {
                self.creation_jobs
                    .push((job, super::super::jobs::JobState::Queued));
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(250));
            }
            match self.view {
                View::Containers => {
                    self.containers.render(
                        ui,
                        engine,
                        event_state.revision(Inventory::Containers),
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
                        .render(ui, engine, event_state.revision(Inventory::Images), &mut self.image_actions, stale);
                    if let Some((id, label)) = self.image_actions.take_create_request() {
                        self.image_actions.close_review();
                        self.view = View::Containers;
                        self.create = super::super::create::Create::from_image(id, label);
                        ui.ctx().request_repaint();
                    }
                }
                View::Builds => self
                    .builds
                    .render(ui, engine, &engine_name, &mut self.jobs, stale),
                View::Compose => {
                    self.compose
                        .render(ui, engine, &engine_name, event_state.revision(Inventory::Compose), &mut self.jobs, stale)
                }
                View::Volumes => {
                    if let Some(id) = self.volumes.render(
                        ui,
                        engine,
                        &engine_name,
                        event_state.revision(Inventory::Volumes),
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
                        event_state.revision(Inventory::Networks),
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
    }
}
