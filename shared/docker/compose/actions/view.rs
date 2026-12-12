//! Action controls and the latest status for the selected Compose project.

use super::*;
use crate::docker::page;
use egui::{RichText, Ui};

impl Actions {
    pub fn controls(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        project: &Project,
        stale: bool,
        reviewed: Option<[u8; 32]>,
    ) {
        let in_flight = self.records.get(&engine.job_target())
            .is_some_and(|projects| projects.values().any(|record| record.pending));
        let reason = if stale {
            Some("Wait for the engine connection before changing the project.")
        } else if in_flight {
            Some("Wait for the Compose job on this engine to finish.")
        } else if reviewed.is_none() {
            Some("Validate and review the Compose config before making changes.")
        } else {
            None
        };
        let p = page::theme(ui);
        let mut action_button = |ui: &mut Ui, action: Action| {
            let (icon, fill, color) = match action {
                Action::Up => (crate::lucide::PLAY_FILLED, p.accent, p.accent_text),
                Action::Stop => (
                    crate::lucide::STOP_FILLED,
                    p.bg_button.lerp_to_gamma(p.warning, 0.14),
                    p.warning,
                ),
                Action::Restart => (crate::lucide::REFRESH_CW, p.bg_button, p.text_primary),
                Action::Down => (crate::lucide::POWER, p.danger_subtle, p.danger),
                Action::Build => (crate::lucide::BOX, p.bg_button, p.text_primary),
                Action::Pull => (crate::lucide::DOWNLOAD, p.bg_button, p.text_primary),
            };
            let button = egui::Button::new(
                RichText::new(format!("{icon}  {}", action.label())).color(color),
            )
            .fill(fill)
            .stroke(egui::Stroke::NONE)
            .rounding(100.0);
            if ui
                .add_enabled(reason.is_none(), page::focus_button(button))
                .on_disabled_hover_text(reason.unwrap_or_default())
                .clicked()
            {
                if let Some(effective_digest) = reviewed {
                    let probe = project.clone();
                    self.confirm = Some(Confirm {
                        action,
                        project: project.clone(),
                        effective_digest,
                        check: Some(Read::start(ui, engine, move |engine, cancel| {
                            footprint(&engine, &probe, Some(cancel))
                        })),
                        result: None,
                        options: Options::default(),
                        error: None,
                    });
                }
            }
        };
        let wide = ui.available_width() >= 470.0;
        ui.horizontal_wrapped(|ui| {
            for action in [Action::Up, Action::Stop, Action::Restart, Action::Down] {
                action_button(ui, action);
            }
            if wide {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    action_button(ui, Action::Pull);
                    action_button(ui, Action::Build);
                });
            } else {
                action_button(ui, Action::Build);
                action_button(ui, Action::Pull);
            }
        });
    }

    pub fn show_status(&self, ui: &mut Ui, engine: &Engine, project: &Project) {
        if let Some(record) = self.records.get(&engine.job_target()).and_then(|jobs| jobs.get(project)) {
            let job = record.job.snapshot();
            let state = match job.state {
                JobState::Queued => "Queued",
                JobState::Running => "Running",
                JobState::Succeeded => "Succeeded",
                JobState::Failed => "Failed",
                JobState::Canceled => "Canceled",
                JobState::Unknown => {
                    "Outcome unknown. Refresh and check the project before retrying."
                }
            };
            ui.label(format!("{} · {state}", job.operation));
            if job.state == JobState::Failed {
                ui.colored_label(page::theme(ui).danger, if job.output.is_empty() {
                    "Compose reported an error. Validate the config and check engine and registry access."
                } else {
                    &job.output
                });
            }
            if matches!(job.state, JobState::Queued | JobState::Running)
                && ui.button("Cancel action").clicked()
            {
                record.job.cancel();
            }
        }
    }
}
