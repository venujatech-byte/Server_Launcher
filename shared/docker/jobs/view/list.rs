//! Draws the Docker job history and state filters.

use super::*;
use crate::docker::ui_kit::{primary_line, row_column};

impl JobsView {
    pub(super) fn list(&mut self, ui: &mut Ui, queue: &mut JobQueue) {
        page::panel(ui, |ui| {
            if let Some(error) = queue.history_error() {
                ui.colored_label(page::theme(ui).warning, error);
            }
            let states = queue
                .records()
                .iter()
                .map(|job| job.snapshot().state)
                .collect::<Vec<_>>();
            let mut clear = false;
            ui.horizontal_wrapped(|ui| {
                egui::Frame::none()
                    .fill(page::theme(ui).bg_input)
                    .rounding(100.0)
                    .inner_margin(3.0)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for (filter, label) in [
                                (Filter::All, "All"),
                                (Filter::Active, "Running"),
                                (Filter::Failed, "Failed"),
                                (Filter::Done, "Done"),
                                (Filter::Unknown, "Unknown"),
                            ] {
                                let count = states
                                    .iter()
                                    .filter(|&&state| filter.matches(state))
                                    .count();
                                if filter != Filter::Unknown
                                    || count > 0
                                    || self.filter == Filter::Unknown
                                {
                                    page::detail_tab(
                                        ui,
                                        &mut self.filter,
                                        filter,
                                        &format!("{label} {count}"),
                                    );
                                }
                            }
                        })
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_clear = states.iter().any(|&state| {
                        matches!(
                            state,
                            JobState::Succeeded | JobState::Failed | JobState::Canceled
                        )
                    });
                    clear = ui
                        .add_enabled(
                            can_clear,
                            page::focus_button(egui::Button::new("Clear finished")),
                        )
                        .on_hover_text("Clear successful, failed, and canceled jobs from this list")
                        .clicked();
                });
            });
            if clear {
                queue.clear_finished();
                ui.ctx().request_repaint();
                if self
                    .selected
                    .is_some_and(|id| !queue.records().iter().any(|job| job.snapshot().id == id))
                {
                    self.selected = None;
                }
            }
            let p = page::theme(ui);
            let width = (ui.available_width() - 40.0).max(0.0);
            let show_started = width >= 330.0;
            let status_width = if width >= 280.0 { 108.0 } else { 80.0 };
            let time_width = if show_started { width * 0.28 } else { 0.0 };
            let operation_width = (width - status_width - time_width).max(36.0);
            let columns = [
                ("OPERATION", operation_width),
                ("STATUS", status_width),
                ("STARTED", time_width),
            ];
            page::table_header(ui, &columns[..if show_started { 3 } else { 2 }]);

            let records = queue.records();
            let revision = queue.revision();
            if self.list_revision != revision {
                self.list_revision = revision;
                self.visible.invalidate();
            }
            self.visible
                .update("", self.filter, records.iter().rev(), |job, filter, _| {
                    filter.matches(job.snapshot().state)
                });
            let rows = &self.visible.rows;
            if rows.is_empty() {
                ui.label(if records.is_empty() {
                    "No jobs yet."
                } else {
                    "No jobs match this filter."
                });
                return;
            }
            let row_content = ui.spacing().interact_size.y
                + ui.spacing().item_spacing.y
                + ui.text_style_height(&egui::TextStyle::Small);
            egui::ScrollArea::vertical()
                .id_salt("docker-jobs-list")
                .max_height(ui.available_height())
                .show_rows(ui, row_content + 8.0, rows.len(), |ui, range| {
                    for index in range {
                        let snapshot = records[records.len() - 1 - rows[index]].snapshot();
                        let selected = self.selected == Some(snapshot.id)
                            || (self.selected.is_none() && rows[index] == 0);
                        if page::table_row(
                            ui,
                            snapshot.id,
                            &snapshot.details.label,
                            index,
                            selected,
                            true,
                            row_content,
                            |ui| {
                                row_column(ui, operation_width, row_content, |ui| {
                                    ui.horizontal(|ui| {
                                        if operation_width >= 100.0 {
                                            let icon = if snapshot.operation == "build" {
                                                crate::lucide::BOX
                                            } else {
                                                crate::lucide::TERMINAL
                                            };
                                            egui::Frame::none()
                                                .fill(p.bg_button)
                                                .rounding(8.0)
                                                .inner_margin(8.0)
                                                .show(ui, |ui| {
                                                    ui.colored_label(p.text_secondary, icon);
                                                });
                                        }
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&snapshot.details.label).strong(),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(&snapshot.details.label);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&snapshot.target.machine)
                                                        .small()
                                                        .color(p.text_muted),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(snapshot.target.label());
                                        });
                                    });
                                });
                                ui.allocate_ui_with_layout(
                                    egui::vec2(status_width, row_content),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        let (label, color) = state_badge(ui, snapshot.state);
                                        chip(ui, &job_badge_label(snapshot.state, label), color);
                                    },
                                );
                                if show_started {
                                    row_column(ui, time_width, row_content, |ui| {
                                        primary_line(ui, |ui| {
                                            ui.add(
                                                egui::Label::new(stamp(snapshot.started_at))
                                                    .truncate(),
                                            );
                                        });
                                        if snapshot.started_at.is_some()
                                            && (snapshot.finished_at.is_some()
                                                || active(snapshot.state))
                                        {
                                            let prefix = if snapshot.finished_at.is_some() {
                                                "Took"
                                            } else {
                                                "Running for"
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!(
                                                        "{prefix} {}",
                                                        elapsed(&snapshot)
                                                    ))
                                                    .small()
                                                    .color(p.text_muted),
                                                )
                                                .truncate(),
                                            );
                                        }
                                    });
                                }
                                if ui.available_width() >= 15.0 {
                                    row_column(ui, ui.available_width(), row_content, |ui| {
                                        primary_line(ui, |ui| {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.colored_label(
                                                        p.text_muted,
                                                        crate::lucide::CHEVRON_RIGHT,
                                                    );
                                                },
                                            );
                                        })
                                    });
                                }
                            },
                        ) {
                            self.selected = Some(snapshot.id);
                        }
                    }
                });
        });
    }
}
