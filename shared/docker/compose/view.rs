//! Draws the Compose project list with its search and status filters.

use super::*;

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
            let row_content = (ui.text_style_height(&egui::TextStyle::Body)
                + ui.text_style_height(&egui::TextStyle::Small)
                + ui.spacing().item_spacing.y)
                .ceil();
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
                                    page::column(ui, name_width, 0.0, |ui| {
                                        let name =
                                            egui::Label::new(RichText::new(&project.name).strong())
                                                .truncate();
                                        ui.add(name).on_hover_text(&project.name);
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
                                    page::column(ui, status_width, 20.0, |ui| {
                                        let p = page::theme(ui);
                                        page::status_dot(
                                            ui,
                                            status,
                                            if running == Some(true) {
                                                p.success
                                            } else {
                                                p.text_muted
                                            },
                                            running == Some(true),
                                        );
                                    });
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
