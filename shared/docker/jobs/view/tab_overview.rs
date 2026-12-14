//! Draw job progress, target, timing, and reconciliation in Overview.

use super::*;
use crate::docker::ui_kit::detail_card;

impl JobsView {
    pub(super) fn overview(
        &mut self,
        ui: &mut Ui,
        job: &super::super::Job,
        snapshot: &JobSnapshot,
        connected: Option<&Engine>,
        operation: &str,
        has_output: bool,
    ) {
        let p = page::theme(ui);
        if snapshot.state.active() {
            let (stage, _) = job.activity();
            let text = if snapshot.state == JobState::Queued {
                "Waiting in the engine queue".to_owned()
            } else {
                job.build_progress()
                    .unwrap_or_else(|| if stage.is_empty() { "Starting" } else { stage }.into())
            };
            ui.horizontal(|ui| {
                ui.spinner();
                ui.add(egui::Label::new(text).wrap());
            });
        }
        if snapshot.state == JobState::Failed {
            egui::Frame::none()
                .fill(p.bg_card.lerp_to_gamma(p.danger, 0.12))
                .rounding(12.0)
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let label = if snapshot.started_at.is_some() {
                        format!("{operation} failed after {}", elapsed(snapshot))
                    } else {
                        format!("{operation} failed")
                    };
                    ui.horizontal(|ui| {
                        chip(ui, crate::lucide::X, p.danger);
                        ui.vertical(|ui| {
                            ui.colored_label(p.danger, RichText::new(label).strong());
                            ui.label(if !has_output {
                                "No error output was captured for this job."
                            } else {
                                "See the job output in Logs."
                            });
                        });
                    });
                });
        }
        if snapshot.state == JobState::Unknown {
            self.unknown(ui, connected, snapshot);
        }
        egui::Frame::none()
            .fill(p.bg_subtle)
            .rounding(10.0)
            .inner_margin(egui::Margin::symmetric(9.0, 6.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 2.0;
                let transport = if snapshot.target.machine == "This PC" {
                    "Local"
                } else {
                    "SSH"
                };
                ui.allocate_ui_with_layout(
                    egui::vec2(
                        ui.available_width(),
                        ui.text_style_height(&egui::TextStyle::Small) + 4.0,
                    ),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        chip(ui, transport, p.text_muted);
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.label(RichText::new("Target").small().color(p.text_muted));
                        });
                    },
                );
                let endpoint = &snapshot.target.endpoint;
                let machine_label =
                    egui::Label::new(RichText::new(&snapshot.target.machine).monospace().strong())
                        .truncate();
                let endpoint_label =
                    egui::Label::new(RichText::new(endpoint).monospace().color(p.text_muted))
                        .truncate();
                if ui.available_width() >= 380.0 {
                    ui.columns(2, |columns| {
                        columns[0]
                            .add(machine_label)
                            .on_hover_text(&snapshot.target.machine);
                        columns[1]
                            .add(endpoint_label.halign(egui::Align::Max))
                            .on_hover_text(endpoint);
                    });
                } else {
                    ui.add(machine_label)
                        .on_hover_text(&snapshot.target.machine);
                    ui.add(endpoint_label).on_hover_text(endpoint);
                }
            });
        let time_card = |label, at: Option<SystemTime>| {
            let at = at.map(chrono::DateTime::<chrono::Local>::from);
            (
                label,
                at.map_or_else(|| "—".into(), |date| date.format("%H:%M:%S").to_string()),
                at.map_or_else(String::new, |date| date.format("%b %-d").to_string()),
            )
        };
        let metrics = [
            time_card("Queued", Some(snapshot.queued_at)),
            time_card("Started", snapshot.started_at),
            time_card("Finished", snapshot.finished_at),
            (
                "Elapsed",
                elapsed(snapshot),
                if snapshot.finished_at.is_some() {
                    "total".into()
                } else {
                    String::new()
                },
            ),
        ];
        let cols = if ui.available_width() >= 440.0 { 4 } else { 2 };
        for row in metrics.chunks(cols) {
            ui.columns(cols, |columns| {
                for (column, (label, value, note)) in columns.iter_mut().zip(row) {
                    detail_card(column, |ui| {
                        ui.colored_label(p.text_muted, *label);
                        page::truncated(ui, RichText::new(value).strong());
                        ui.label(RichText::new(note).small().color(p.text_muted));
                    });
                }
            });
        }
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
        if page::action_clicked(
            ui,
            engine.is_some() && check.pending.is_none(),
            egui::Button::new("Recheck engine state"),
            "Connect to this job’s engine to check its current state.",
        ) {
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
