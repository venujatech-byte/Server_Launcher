//! Draws the Docker job history and state filters.

use super::*;

impl JobsView {
    pub(super) fn list(&mut self, ui: &mut Ui, queue: &mut JobQueue, machine: &str) {
        page::panel(ui, |ui| {
            if let Some(error) = queue.history_error() {
                ui.colored_label(page::theme(ui).warning, error);
            }
            let states = queue
                .records()
                .iter()
                .map(|job| job.snapshot())
                .filter_map(|job| (job.target.machine == machine).then_some(job.state))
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
                queue.clear_finished(machine);
                ui.ctx().request_repaint();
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
            self.visible.update(
                machine,
                self.filter,
                records.iter().rev(),
                |job, filter, _| {
                    let snapshot = job.snapshot();
                    snapshot.target.machine == machine && filter.matches(snapshot.state)
                },
            );
            let rows = &self.visible.rows;
            let row_id = |offset: usize| records[records.len() - 1 - offset].snapshot().id;
            if !rows
                .iter()
                .any(|&offset| self.selected == Some(row_id(offset)))
            {
                self.selected = rows.first().map(|&offset| row_id(offset));
            }
            if rows.is_empty() {
                ui.label(if states.is_empty() {
                    "No jobs for this PC yet."
                } else {
                    "No jobs match this filter."
                });
                return;
            }
            let label_height = ui.text_style_height(&egui::TextStyle::Body);
            let small_height = ui.text_style_height(&egui::TextStyle::Small);
            let two_lines = (label_height + small_height + 2.0).ceil();
            let row_content = (two_lines + 8.0).max(ui.spacing().interact_size.y);
            egui::ScrollArea::vertical()
                .id_salt("docker-jobs-list")
                .max_height(ui.available_height())
                .show_rows(ui, row_content + 8.0, rows.len(), |ui, range| {
                    for index in range {
                        let snapshot = records[records.len() - 1 - rows[index]].snapshot();
                        let selected = self.selected == Some(snapshot.id)
                            || (self.selected.is_none()
                                && index == 0
                                && self.filter == Filter::All);
                        if page::table_row(
                            ui,
                            snapshot.id,
                            &snapshot.details.label,
                            index,
                            selected,
                            true,
                            row_content,
                            |ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(operation_width, two_lines.max(26.0)),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.set_width(operation_width);
                                        if operation_width >= 100.0 {
                                            let icon = if snapshot.operation == "build" {
                                                crate::lucide::BOX
                                            } else {
                                                crate::lucide::TERMINAL
                                            };
                                            egui::Frame::none()
                                                .fill(p.bg_button)
                                                .rounding(8.0)
                                                .inner_margin(6.0)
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
                                    },
                                );
                                page::column(ui, status_width, small_height + 4.0, |ui| {
                                    let (label, color) = state_badge(ui, snapshot.state);
                                    chip(ui, &job_badge_label(snapshot.state, label), color);
                                });
                                if show_started {
                                    let show_elapsed = snapshot.started_at.is_some()
                                        && (snapshot.finished_at.is_some()
                                            || active(snapshot.state));
                                    page::column(
                                        ui,
                                        time_width,
                                        if show_elapsed {
                                            two_lines
                                        } else {
                                            label_height
                                        },
                                        |ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            ui.add(
                                                egui::Label::new(stamp(snapshot.started_at))
                                                    .truncate(),
                                            );
                                            if show_elapsed {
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
                                        },
                                    );
                                }
                                if ui.available_width() >= 15.0 {
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(ui.available_width(), label_height),
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.colored_label(
                                                p.text_muted,
                                                crate::lucide::CHEVRON_RIGHT,
                                            );
                                        },
                                    );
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
