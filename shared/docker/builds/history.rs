//! Render the build list and its filter controls.

use super::*;

impl Builds {
    pub(super) fn history_panel(&mut self, ui: &mut Ui, target: &super::super::jobs::JobTarget, revision: u64) {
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
            if self.history_target.as_ref() != Some(target) {
                self.history_target = Some(target.clone());
                self.visible.invalidate();
            }
            let mut has_builds = false;
            if self.visible.update("", (self.filter, revision), &self.history, |record, (filter, _), _| {
                let Some(state) = record.job.state_on(target) else { return false };
                has_builds = true;
                filter.is_none_or(|wanted| wanted == state)
            }) {
                self.has_builds = has_builds;
                self.visible.rows.reverse();
            }
            if self.visible.rows.is_empty() {
                ui.colored_label(p.text_muted, if self.has_builds {
                    "No builds match this filter."
                } else {
                    "No builds on this engine yet."
                });
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt("docker-build-history")
                .max_height(ui.available_height())
                .show_rows(ui, 32.0, self.visible.rows.len(), |ui, range| {
                    for &index in &self.visible.rows[range] {
                        let record = &self.history[index];
                        let job = record.job.snapshot();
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
                });
        });
    }
}
