//! Draws the Docker job history and state filters.

use super::*;

#[derive(Default)]
pub(super) struct History {
    machine: String,
    pub(super) selected: Option<usize>,
    revision: Option<u64>,
    pub(super) entries: Vec<(usize, std::sync::Arc<JobSnapshot>)>,
    pub(super) rows: [Vec<usize>; 5],
}

impl History {
    pub(super) fn refresh(&mut self, queue: &JobQueue, machine: &str) {
        let revision = queue.revision();
        if self.revision == Some(revision) && self.machine == machine {
            return;
        }
        self.revision = Some(revision);
        machine.clone_into(&mut self.machine);
        // Rebind the selection by stable job ID only when the cached rows change.
        let selected_id = self.selected.take().map(|offset| self.entries[offset].1.id);
        self.entries.clear();
        for rows in &mut self.rows {
            rows.clear();
        }
        for (index, job) in queue.records().iter().enumerate().rev() {
            let data = job.data.lock().unwrap();
            if data.target.machine != machine {
                continue;
            }
            let group = match data.state {
                JobState::Running | JobState::Queued => Filter::Active,
                JobState::Failed => Filter::Failed,
                JobState::Succeeded | JobState::Canceled => Filter::Done,
                JobState::Unknown => Filter::Unknown,
            };
            if selected_id == Some(data.id) {
                self.selected = Some(self.entries.len());
            }
            self.rows[Filter::All as usize].push(self.entries.len());
            self.rows[group as usize].push(self.entries.len());
            self.entries.push((index, data.clone()));
        }
    }
}

impl JobsView {
    pub(super) fn list(&mut self, ui: &mut Ui, queue: &mut JobQueue, machine: &str) {
        page::panel(ui, |ui| {
            if let Some(error) = queue.history_error() {
                ui.colored_label(page::theme(ui).warning, error);
            }
            self.history.refresh(queue, machine);
            let count = |filter: Filter| self.history.rows[filter as usize].len();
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
                                let count = count(filter);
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
                    let can_clear = count(Filter::Done) + count(Filter::Failed) > 0;
                    clear = ui
                        .add_enabled(
                            can_clear,
                            page::focus_button(egui::Button::new("Clear finished")),
                        )
                        .on_hover_text("Clear successful, failed, and canceled jobs from this list")
                        .on_disabled_hover_text("No finished jobs can be cleared.")
                        .clicked();
                });
            });
            if clear {
                queue.clear_finished(machine);
                self.history.refresh(queue, machine);
                ui.ctx().request_repaint();
            }
            let p = page::theme(ui);
            let width = (ui.available_width() - 40.0).max(0.0);
            let show_started = width >= 330.0;
            let status_width = if width >= 280.0 { 108.0 } else { 80.0 };
            let time_width = if show_started { width * 0.28 } else { 0.0 };
            let operation_width = (width - status_width - time_width).max(36.0);
            let started = if show_started { "Started" } else { "" };
            page::table_header(ui, ["Operation", "Status", started], [operation_width, status_width, time_width]);

            let rows = &self.history.rows[self.filter as usize];
            let entries = &self.history.entries;
            if !self.history.selected.is_some_and(|offset| rows.binary_search(&offset).is_ok()) {
                self.history.selected = rows.first().copied();
            }
            if rows.is_empty() {
                ui.label(if entries.is_empty() {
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
                        let snapshot = &entries[rows[index]].1;
                        let selected = self.history.selected == Some(rows[index]);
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
                                    job_badge(ui, snapshot.state);
                                });
                                if show_started {
                                    let show_elapsed = snapshot.started_at.is_some()
                                        && (snapshot.finished_at.is_some()
                                            || snapshot.state.active());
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
                                                            elapsed(snapshot)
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
                            self.history.selected = Some(rows[index]);
                        }
                    }
                });
        });
    }
}
