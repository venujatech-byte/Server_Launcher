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
            let query = self.search.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .id_salt("docker-jobs-list")
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    let mut index = 0;
                    for job in queue.records().iter().rev() {
                        let snapshot = job.snapshot();
                        let target = snapshot.target.label();
                        if !self.filter.matches(snapshot.state)
                            || !(snapshot.details.label.to_lowercase().contains(&query)
                                || target.to_lowercase().contains(&query))
                        {
                            continue;
                        }
                        let selected = self.selected == Some(snapshot.id);
                        let fill = if selected {
                            page::theme(ui).bg_card_active
                        } else if index % 2 == 0 {
                            page::theme(ui).bg_subtle
                        } else {
                            page::theme(ui).bg_card
                        };
                        index += 1;
                        ui.push_id(snapshot.id, |ui| {
                            egui::Frame::none()
                                .fill(fill)
                                .rounding(7.0)
                                .inner_margin(6.0)
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        let title = egui::Label::new(
                                            RichText::new(&snapshot.details.label).strong(),
                                        )
                                        .sense(egui::Sense::click())
                                        .truncate()
                                        .halign(egui::Align::Min);
                                        if page::table_label(ui, operation_width, title)
                                            .on_hover_text(&snapshot.details.label)
                                            .clicked()
                                        {
                                            self.selected = Some(snapshot.id);
                                        }
                                        let (label, color) = state_badge(ui, snapshot.state);
                                        page::column(ui, status_width, 20.0,
                                            |ui| {
                                                chip(ui, label, color);
                                            },
                                        );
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
                                            RichText::new(target).small().color(page::theme(ui).text_muted),
                                        )
                                        .truncate(),
                                    );
                                });
                        });
                    }
                    if index == 0 {
                        ui.label(if queue.records().is_empty() {
                            "No jobs yet."
                        } else {
                            "No jobs match these filters."
                        });
                    }
                });
        });
    }
}
