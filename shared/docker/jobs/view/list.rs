//! Draws the searchable Docker job list.

use super::*;

impl JobsView {
    pub(super) fn list(&mut self, ui: &mut Ui, queue: &JobQueue) {
        page::panel(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                page::search(ui, &mut self.search, "Search jobs");
                for (filter, label) in [
                    (Filter::All, "All"),
                    (Filter::Active, "Active"),
                    (Filter::Succeeded, "Succeeded"),
                    (Filter::Failed, "Failed"),
                    (Filter::Unknown, "Unknown"),
                ] {
                    page::filter(ui, &mut self.filter, filter, label);
                }
            });
            let p = page::theme(ui);
            let width = (ui.available_width() - 34.0).max(120.0);
            let show_started = width >= 345.0;
            let status_width = if width >= 280.0 { 115.0 } else { 90.0 };
            let time_width = if show_started { width * 0.27 } else { 0.0 };
            let operation_width = (width - status_width - time_width).max(50.0);
            let mut columns = vec![("OPERATION", operation_width), ("STATUS", status_width)];
            if show_started {
                columns.push(("STARTED", time_width));
            }
            page::table_header(ui, &columns);
            let records = queue.records();
            let revision = queue.revision();
            if self.list_revision != revision {
                self.list_revision = revision;
                self.visible.invalidate();
            }
            self.visible.update(
                &self.search,
                self.filter,
                records.iter().rev(),
                |job, filter, query| {
                    let data = job.data.lock().unwrap();
                    filter.matches(data.state)
                        && (query.is_empty()
                            || data.details.label.to_lowercase().contains(query)
                            || data.target.label().to_lowercase().contains(query))
                },
            );
            let rows = &self.visible.rows;
            if rows.is_empty() {
                ui.label(if records.is_empty() {
                    "No jobs yet."
                } else {
                    "No jobs match these filters."
                });
                return;
            }
            let small = ui.text_style_height(&egui::TextStyle::Small);
            let first_line = ui
                .text_style_height(&egui::TextStyle::Body)
                .max(ui.spacing().interact_size.y)
                .max(small + 4.0)
                .max(20.0);
            let row_content = first_line + ui.spacing().item_spacing.y + small;
            egui::ScrollArea::vertical()
                .id_salt("docker-jobs-list")
                .max_height(ui.available_height())
                .show_rows(ui, row_content + 8.0, rows.len(), |ui, range| {
                    for index in range {
                        let snapshot = records[records.len() - 1 - rows[index]].snapshot();
                        let selected = self.selected == Some(snapshot.id);
                        if page::table_row(
                            ui,
                            snapshot.id,
                            &snapshot.details.label,
                            index,
                            selected,
                            true,
                            row_content,
                            |ui| {
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        cell(
                                            ui,
                                            &snapshot.details.label,
                                            operation_width,
                                            p.text_primary,
                                        );
                                        let (label, color) = state_badge(ui, snapshot.state);
                                        page::column(ui, status_width, first_line, |ui| {
                                            chip(ui, label, color);
                                        });
                                        if show_started {
                                            cell(
                                                ui,
                                                &stamp(
                                                    snapshot
                                                        .started_at
                                                        .or(Some(snapshot.queued_at)),
                                                ),
                                                time_width,
                                                p.text_muted,
                                            );
                                        }
                                    });
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(snapshot.target.label())
                                                .small()
                                                .color(p.text_muted),
                                        )
                                        .truncate(),
                                    );
                                });
                            },
                        ) {
                            self.selected = Some(snapshot.id);
                        }
                    }
                });
        });
    }
}
