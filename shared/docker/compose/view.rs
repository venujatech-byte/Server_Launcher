//! Draws the Compose project list with its search and status filters.

use super::*;
use crate::docker::ui_kit::{chip, primary_line, row_column};

impl Compose {
    pub(super) fn projects(
        &mut self,
        ui: &mut Ui,
        target: &JobTarget,
        stale: bool,
    ) -> Option<Project> {
        let mut chosen = None;
        page::panel(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                page::search(ui, &mut self.search, "Search projects");
                page::filter(ui, &mut self.filter, Filter::All, "All");
                page::filter(ui, &mut self.filter, Filter::Running, "Running");
                page::filter(ui, &mut self.filter, Filter::Stopped, "Stopped");
            });
            if let Some(error) = &self.list_error {
                ui.colored_label(page::theme(ui).danger, error);
            }
            if !self.list_loaded && self.list_request.is_some() {
                ui.spinner();
            }
            let query = self.search.trim().to_lowercase();
            let name_width = ui.available_width() * 0.59;
            let status_width = (ui.available_width() - name_width - 26.0).max(0.0);
            page::table_header(ui, &[("PROJECT", name_width), ("STATUS", status_width)]);
            let row_content = (ui.spacing().interact_size.y
                + ui.text_style_height(&egui::TextStyle::Small)
                + ui.spacing().item_spacing.y)
                .ceil();
            let badge_height = ui.text_style_height(&egui::TextStyle::Small) + 4.0;
            egui::ScrollArea::vertical()
                .id_salt("compose-projects")
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    let mut index = 0;
                    let mut record =
                        |ui: &mut Ui, project: &Project, status: &str, running: Option<bool>| {
                            if (self.filter == Filter::Running && running != Some(true))
                                || (self.filter == Filter::Stopped && running != Some(false))
                                || !(project.name.contains(&query)
                                    || project.directory.to_lowercase().contains(&query))
                            {
                                return;
                            }
                            let selected = self.selected.as_ref() == Some(project);
                            if page::table_row(
                                ui,
                                &project.name,
                                &project.name,
                                index,
                                selected,
                                !stale,
                                row_content,
                                |ui| {
                                    row_column(ui, name_width, row_content, |ui| {
                                        primary_line(ui, |ui| {
                                            let name = egui::Label::new(
                                                RichText::new(&project.name).strong(),
                                            )
                                            .truncate();
                                            ui.add(name).on_hover_text(&project.name);
                                        });
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&project.directory)
                                                    .small()
                                                    .color(page::theme(ui).text_muted),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&project.directory);
                                    });
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(status_width, badge_height),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            let p = page::theme(ui);
                                            let (dot, color) = if running == Some(true) {
                                                ("●", p.success)
                                            } else {
                                                ("○", p.text_muted)
                                            };
                                            chip(ui, &format!("{dot} {status}"), color);
                                        },
                                    );
                                },
                            ) {
                                chosen = Some(project.clone());
                            }
                            index += 1;
                        };
                    for row in &self.rows {
                        record(ui, &row.project, &row.status, Some(row.running));
                    }
                    for (engine, project) in &self.opened {
                        if engine == target && !self.rows.iter().any(|row| &row.project == project)
                        {
                            record(ui, project, "Opened", None);
                        }
                    }
                    if index == 0 && self.list_loaded {
                        ui.label("No Compose projects match these filters.");
                    }
                });
        });
        chosen
    }
}
