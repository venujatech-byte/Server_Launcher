//! Render the build list and its filter controls.

use super::*;
use crate::docker::ui_kit::cell;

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
            self.visible.show_rows(ui, "docker-build-history", 24.0, |ui, _, index| {
                let record = &self.history[index];
                let job = record.job.shared_snapshot();
                let project = Path::new(&record.spec.directory)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(&record.spec.directory);
                let queued: chrono::DateTime<chrono::Local> = job.queued_at.into();
                let active = self.selected == Some(index);
                if page::table_row(ui, index, project, index, active, true, 24.0, |ui| {
                    cell(ui, project, width * columns[0].0, p.text_primary);
                    cell(ui, &record.spec.tag, width * columns[1].0, p.text_primary);
                    let status = state(job.state);
                    let check = record.check.then(|| format!("Check · {status}"));
                    cell(ui, check.as_deref().unwrap_or(status), width * columns[2].0, job.state.color(&p));
                    cell(ui, &queued.format("%H:%M").to_string(), width * columns[3].0, p.text_muted);
                }) {
                    self.selected = Some(index);
                }
            });
        });
    }
}
