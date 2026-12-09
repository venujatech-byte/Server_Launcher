//! Render the build list and the selected build details.

use super::*;

impl Builds {
    pub(super) fn history_panel(&mut self, ui: &mut Ui, target: &super::super::jobs::JobTarget) {
        let p = page::theme(ui);
        egui::Frame::none().inner_margin(12.0).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Build history");
                for (state, label) in [
                    (None, "All"),
                    (Some(JobState::Succeeded), "Succeeded"),
                    (Some(JobState::Failed), "Failed"),
                    (Some(JobState::Running), "Running"),
                ] {
                    page::filter(ui, &mut self.filter, state, label);
                }
            });
            let columns = [
                (0.30, "PROJECT"),
                (0.28, "TAG"),
                (0.24, "STATUS"),
                (0.12, "WHEN"),
            ];
            let width = (ui.available_width() - 26.0).max(0.0);
            page::table_header(ui, &columns.map(|(fraction, heading)| (heading, width * fraction)));
            egui::ScrollArea::vertical()
                .id_salt("docker-build-history")
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    let mut displayed = false;
                    for (index, record) in self.history.iter().enumerate().rev() {
                        let job = record.job.snapshot();
                        if job.target != *target {
                            continue;
                        }
                        if self.filter.is_some_and(|state| job.state != state) {
                            continue;
                        }
                        displayed = true;
                        let project = Path::new(&record.spec.directory)
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or(&record.spec.directory);
                        let queued: chrono::DateTime<chrono::Local> = job.queued_at.into();
                        let active = self.selected == Some(index);
                        let fill = if active {
                            p.bg_card_active
                        } else if index % 2 == 0 {
                            p.bg_subtle
                        } else {
                            p.bg_card
                        };
                        egui::Frame::none()
                            .fill(fill)
                            .rounding(6.0)
                            .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let label = egui::Label::new(RichText::new(project).strong())
                                        .truncate()
                                        .halign(egui::Align::Min)
                                        .sense(egui::Sense::click());
                                    if page::table_label(ui, width * columns[0].0, label)
                                        .on_hover_text(project)
                                        .clicked()
                                    {
                                        self.selected = Some(index);
                                    }
                                    super::super::containers::cell(
                                        ui,
                                        &record.spec.tag,
                                        width * columns[1].0,
                                        p.text_primary,
                                    );
                                    let color = match job.state {
                                        JobState::Succeeded => p.success,
                                        JobState::Running => p.info,
                                        JobState::Failed => p.danger,
                                        JobState::Unknown => p.warning,
                                        _ => p.text_muted,
                                    };
                                    let status = if record.check {
                                        format!("Check · {}", state(job.state))
                                    } else {
                                        state(job.state).into()
                                    };
                                    super::super::containers::cell(
                                        ui,
                                        &status,
                                        width * columns[2].0,
                                        color,
                                    );
                                    super::super::containers::cell(
                                        ui,
                                        &queued.format("%H:%M").to_string(),
                                        width * columns[3].0,
                                        p.text_muted,
                                    );
                                });
                            });
                        if matches!(job.state, JobState::Queued | JobState::Running) {
                            ui.ctx().request_repaint_after(Duration::from_millis(250));
                        }
                    }
                    if !displayed {
                        let message = if self.count_for(target) == 0 {
                            "No builds on this engine yet."
                        } else {
                            "No builds match this filter."
                        };
                        ui.colored_label(p.text_muted, message);
                    }
                });
        });
    }

    pub(super) fn build_details(&mut self, ui: &mut Ui) {
        let Some(index) = self.selected else { return };
        let record = &self.history[index];
        let job = record.job.snapshot();
        egui::Frame::none().fill(page::theme(ui).bg_card).rounding(12.0).inner_margin(12.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(&record.spec.tag).text_style(egui::TextStyle::Heading).strong().color(page::theme(ui).text_primary));
            ui.label(RichText::new(&record.engine_name).small().color(page::theme(ui).text_muted));
            ui.columns(2, |columns| {
                page::tile(&mut columns[0], "Project folder", &record.spec.directory);
                page::tile(&mut columns[1], "Image tag", &record.spec.tag);
            });
            if matches!(job.state, JobState::Queued | JobState::Running) && ui.button("Cancel build").clicked() {
                record.job.cancel();
            }
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Dockerfile, "Dockerfile");
                ui.selectable_value(&mut self.tab, Tab::Context, "Context");
                ui.selectable_value(&mut self.tab, Tab::Log, "Build log");
            });
            let progress = record.progress.lock().unwrap();
            if let Some(id) = &progress.image_id { ui.label(format!("Verified image: {id}")); }
            egui::ScrollArea::vertical().id_salt("docker-build-details")
                .max_height(ui.available_height())
                .stick_to_bottom(self.tab == Tab::Log).show(ui, |ui| {
                    if !job.output.trim().is_empty() { ui.label(job.output.trim()); }
                    match self.tab {
                    Tab::Dockerfile => { page::code(ui, if progress.dockerfile.is_empty() { "Preview unavailable." } else { &progress.dockerfile }); }
                    Tab::Context => {
                        ui.label(format!("Project folder: {}", record.spec.directory));
                        ui.label(format!("Dockerfile: {}", record.spec.dockerfile));
                        if let Some((count, bytes)) = record.upload {
                            ui.label(format!("Reviewed local snapshot: {count} files · {bytes} bytes"));
                        }
                        ui.label("Docker applies the project’s .dockerignore when reading the context.");
                    }
                    Tab::Log => { page::code(ui, if !progress.show_job_output {
                        "Build output is hidden for builds that use a secret file."
                    } else if progress.log.is_empty() {
                        "No build output yet."
                    } else {
                        &progress.log
                    }); }
                    }
                });
        });
    }

}
