//! Render the shared Docker job header and switch between Overview and Logs.

use super::*;

impl JobsView {
    pub(super) fn details(
        &mut self,
        ui: &mut Ui,
        queue: &JobQueue,
        connected: Option<&Engine>,
        builds: &crate::docker::builds::Builds,
        machine: &str,
    ) -> Option<u64> {
        let mut rebuild = None;
        page::panel(ui, |ui| {
            let job = self
                .history
                .selected
                .and_then(|offset| self.history.entries.get(offset))
                .filter(|(_, row)| row.target.machine == machine)
                .and_then(|(index, _)| queue.records().get(*index));
            let Some(job) = job else {
                self.history.selected = None;
                self.detail_tab = None;
                self.output_report = None;
                ui.label("Select a job to see its details.");
                return;
            };
            rebuild = self.render_job(ui, job, connected, builds);
        });
        rebuild
    }

    pub(super) fn render_job(
        &mut self,
        ui: &mut Ui,
        job: &super::super::Job,
        connected: Option<&Engine>,
        builds: &crate::docker::builds::Builds,
    ) -> Option<u64> {
        let snapshot = job.shared_snapshot();
        let p = page::theme(ui);
        let (operation, subject) = snapshot.details.label.split_once(" · ").map_or(
            (snapshot.details.label.as_str(), None),
            |(operation, subject)| (operation, Some(subject)),
        );
        let active = snapshot.state.active();
        let requested = active && job.cancel_requested();
        let cancel_label = if requested {
            "Cancel requested"
        } else {
            "Cancel job"
        };
        ui.horizontal_wrapped(|ui| {
            ui.heading(RichText::new(operation).strong());
            if let Some(subject) = subject {
                chip(ui, subject, p.info);
            }
            let controls_width = active.then(|| {
                let text_width = |text, style: egui::TextStyle| {
                    ui.painter()
                        .layout_no_wrap(text, style.resolve(ui.style()), p.text_primary)
                        .size()
                        .x
                };
                text_width(cancel_label.into(), egui::TextStyle::Button)
                    + text_width(
                        snapshot.state.label("Unknown").into(),
                        egui::TextStyle::Small,
                    )
                    + 2.0 * ui.spacing().button_padding.x
                    + 12.0
                    + ui.spacing().item_spacing.x
            });
            if controls_width.is_some_and(|width| ui.available_size_before_wrap().x < width) {
                ui.end_row();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(width) = controls_width {
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, ui.spacing().interact_size.y),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            job_badge(ui, snapshot.state);
                            if ui
                                .add_enabled(
                                    !requested,
                                    egui::Button::new(cancel_label).fill(p.danger_subtle),
                                )
                                .on_disabled_hover_text("Cancellation has already been requested.")
                                .clicked()
                            {
                                job.cancel();
                            }
                        },
                    );
                } else {
                    job_badge(ui, snapshot.state);
                }
            });
        });

        let selection = self
            .detail_tab
            .get_or_insert((snapshot.id, DetailTab::Overview));
        if selection.0 != snapshot.id {
            *selection = (snapshot.id, DetailTab::Overview);
        }
        ui.horizontal(|ui| {
            page::detail_tab(ui, &mut selection.1, DetailTab::Overview, "Overview");
            page::detail_tab(ui, &mut selection.1, DetailTab::Logs, "Logs");
        });
        let tab = selection.1;
        if active {
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }

        let (_, live) = job.activity();
        let stored = if snapshot.output.trim().is_empty() {
            live
        } else {
            std::sync::Arc::clone(&snapshot.output)
        };
        let report = self.output_report(job.build_output(), stored);
        let mut rebuild = None;
        let scroll = egui::ScrollArea::vertical()
            .id_salt(("docker-job-details", snapshot.id, tab))
            .max_height(ui.available_height());
        match tab {
            DetailTab::Overview => {
                scroll.show(ui, |ui| {
                    if !active && snapshot.operation == "build" && snapshot.state != JobState::Unknown {
                        let available = connected.is_some_and(|engine| {
                            engine.job_target() == snapshot.target
                                && builds.can_rebuild(snapshot.id, &snapshot.target)
                        });
                        let label = format!("{}  Rebuild", crate::lucide::REFRESH_CW);
                        if ui
                            .add_enabled(available, page::focus_button(page::primary(ui, &label)))
                            .on_hover_text("Review the build settings before submitting a new build")
                            .on_disabled_hover_text(
                                "Reconnect to the original engine. For generated images, reopen Dockerize from Servers to review a fresh build.",
                            )
                            .clicked()
                        {
                            rebuild = Some(snapshot.id);
                        }
                    }
                    self.overview(ui, job, &snapshot, connected, operation, !report.trim().is_empty());
                });
            }
            DetailTab::Logs => self.output(ui, &report, &snapshot, scroll),
        }
        rebuild
    }
}
