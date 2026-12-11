//! Draws job output, progress and the engine reconciliation panel.

use super::*;

impl JobsView {
    pub(super) fn details(&mut self, ui: &mut Ui, queue: &JobQueue, connected: Option<&Engine>) {
        page::panel(ui, |ui| {
            let id = self.selected;
            let job = queue
                .records()
                .iter()
                .find(|job| Some(job.snapshot().id) == id)
                .or_else(|| {
                    if id.is_none() {
                        queue.records().back()
                    } else {
                        None
                    }
                });
            let Some(job) = job else {
                self.selected = None;
                ui.label("Select a job to see its details.");
                return;
            };
            let snapshot = job.snapshot();
            if snapshot.started_at.is_some() && snapshot.finished_at.is_none() {
                ui.ctx().request_repaint_after(Duration::from_secs(1));
            }
            ui.label(
                RichText::new(&snapshot.details.label)
                    .text_style(egui::TextStyle::Heading)
                    .strong()
                    .color(page::theme(ui).text_primary),
            );
            ui.horizontal_wrapped(|ui| {
                let (label, color) = state_badge(ui, snapshot.state);
                chip(ui, label, color);
                if active(snapshot.state) {
                    let requested = job.cancel_requested();
                    if ui
                        .add_enabled(
                            !requested,
                            egui::Button::new(if requested {
                                "Cancel requested"
                            } else {
                                "Cancel job"
                            }).fill(page::theme(ui).danger_subtle),
                        )
                        .clicked()
                    {
                        job.cancel();
                    }
                }
            });
            if active(snapshot.state) {
                let (stage, _) = job.activity();
                let text = if snapshot.state == JobState::Queued {
                    "Waiting in the engine queue".to_owned()
                } else {
                    job.build_progress().unwrap_or_else(|| {
                        if stage.is_empty() {
                            "Starting".into()
                        } else {
                            stage.into()
                        }
                    })
                };
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(text);
                });
            }
            egui::ScrollArea::vertical()
                .id_salt("docker-job-details")
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    tile(ui, "Target", &snapshot.target.label());
                    ui.horizontal_wrapped(|ui| {
                        tile(ui, "Queued", &stamp(Some(snapshot.queued_at)));
                        tile(ui, "Started", &stamp(snapshot.started_at));
                        tile(ui, "Finished", &stamp(snapshot.finished_at));
                        tile(ui, "Elapsed", &elapsed(&snapshot));
                    });
                    if snapshot.state == JobState::Unknown {
                        self.unknown(ui, connected, &snapshot);
                    }
                    let (_, live) = job.activity();
                    let build = job.build_output();
                    let text = if !snapshot.output.trim().is_empty() {
                        snapshot.output.as_ref()
                    } else if !live.trim().is_empty() {
                        live.as_ref()
                    } else {
                        build.as_deref().unwrap_or("")
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Output").strong().color(page::theme(ui).text_primary));
                        if ui
                            .add_enabled(!text.trim().is_empty(), egui::Button::new("Copy"))
                            .clicked()
                        {
                            ui.ctx().copy_text(text.to_owned());
                        }
                    });
                    if text.trim().is_empty() {
                        ui.label(RichText::new("No job output to show.").color(page::theme(ui).text_muted));
                    } else {
                        page::code(ui, text);
                    }
                });
        });
    }

    fn unknown(&mut self, ui: &mut Ui, connected: Option<&Engine>, snapshot: &JobSnapshot) {
        let check = self.checks.entry(snapshot.id).or_default();
        ui.colored_label(
            page::theme(ui).warning,
            "The engine did not confirm this job’s outcome.",
        );
        if check.pending.is_some() {
            ui.label("Checking the current engine state…");
        }
        if let Some((at, result)) = &check.result {
            ui.label(
                RichText::new(format!("Checked {} · {result}", stamp(Some(*at))))
                    .color(page::theme(ui).text_muted),
            );
        }
        let engine = connected.filter(|engine| engine.job_target() == snapshot.target);
        if ui
            .add_enabled(
                engine.is_some() && check.pending.is_none(),
                egui::Button::new("Recheck engine state"),
            )
            .on_disabled_hover_text("Connect to this job’s engine to check its current state.")
            .clicked()
        {
            if let Some(engine) = engine {
                start_check(
                    ui,
                    engine,
                    snapshot.details.probe.clone(),
                    check,
                    self.epoch,
                );
            }
        }
    }
}
