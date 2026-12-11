//! Render the build list and its filter controls.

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
            page::table_header(
                ui,
                &columns.map(|(fraction, heading)| (heading, width * fraction)),
            );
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
                        if page::table_row(ui, index, project, index, active, true, 24.0, |ui| {
                            super::super::containers::cell(
                                ui,
                                project,
                                width * columns[0].0,
                                p.text_primary,
                            );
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
                        }) {
                            self.selected = Some(index);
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
}
