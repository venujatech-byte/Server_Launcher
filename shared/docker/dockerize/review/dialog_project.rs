//! Render the Dockerize project dialog and consume completed review work.

use super::*;

impl ProjectReview {
    pub fn render(
        &mut self,
        ctx: &Context,
        hosts: &[SshRemoteHost],
        docker: &mut DockerPage,
    ) -> bool {
        if self.console.strong_count() == 0 {
            return false;
        }
        self.invalidate_for_host_change(hosts);
        if let Some(result) = self.detecting.as_ref().and_then(ReviewTask::poll) {
            self.detecting = None;
            match result {
                Ok((directory, facts)) => {
                    self.directory = directory;
                    self.output = facts.output.clone().unwrap_or_default();
                    self.image = facts.name.as_ref().map_or_else(String::new, |name| {
                        let tag = format!("{}:dev", name.trim_start_matches('@'));
                        crate::docker::registry::Destination::parse(&tag)
                            .map_or(String::new(), |_| tag)
                    });
                    self.facts = Some(facts);
                }
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(result) = self.preparing.as_ref().and_then(ReviewTask::poll) {
            self.preparing = None;
            match result {
                Ok(plan) => self.plan = Some(plan),
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(result) = self.preparing_save.as_ref().and_then(ReviewTask::poll) {
            self.preparing_save = None;
            match result {
                Ok(files) => {
                    self.save = files
                        .into_iter()
                        .map(|(asset, review)| SaveFile::new(asset, FileReview::Remote(review)))
                        .collect();
                }
                Err(error) => self.error = Some(error),
            }
        }
        for file in &mut self.save {
            if let Some(result) = file.pending.as_ref().and_then(ReviewTask::poll) {
                file.pending = None;
                match result {
                    Ok(()) => file.saved = true,
                    Err(error) => self.error = Some(error),
                }
            }
        }
        let mut close = false;
        let viewport = ctx.screen_rect().size();
        let width = (viewport.x - 56.0).clamp(200.0, 960.0);
        let id = egui::Id::new("dockerize-project-review");
        crate::modals::modal_backdrop(ctx, id);
        egui::Window::new("Dockerize this project")
            .id(id)
            .title_bar(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width(width)
            .min_width(width)
            .max_width(width)
            .default_height(0.0)
            .frame(
                card(page::theme_for(ctx).bg_main)
                    .rounding(20.0)
                    .inner_margin(14.0),
            )
            .show(ctx, |ui| {
                page::match_widgets(ui);
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.set_width(width);
                let p = page::theme(ui);
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(width - 42.0);
                        ui.heading(RichText::new("Dockerize this project").strong());
                    });
                    close = ui
                        .add(page::focus_button(egui::Button::new(crate::lucide::X)))
                        .on_hover_text("Close Dockerize")
                        .clicked();
                });
                ui.add_space(4.0);
                let footer_height = if width >= 360.0 { 46.0 } else { 92.0 };
                let body_height =
                    (viewport.y - ui.min_rect().height() - footer_height - 44.0).max(75.0);
                let recipe = egui::ScrollArea::vertical()
                    .min_scrolled_height(body_height)
                    .max_height(body_height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        self.mode_tabs(ui);
                        let recipe = self.review_body(ui, hosts, docker);
                        if let Some(error) = &self.error {
                            ui.colored_label(p.danger, error);
                        }
                        if self.preview.is_some() {
                            let divider = ui.separator();
                            if std::mem::take(&mut self.reveal_preview) {
                                divider.scroll_to_me(Some(egui::Align::Min));
                            }
                        }
                        self.show_preview(ui, hosts, docker);
                        self.show_result(ui, hosts, docker);
                        recipe
                    })
                    .inner;
                ui.add_space(4.0);
                close |= self.footer(ui, hosts, docker, recipe);
            });
        !close && self.handoff_machine.is_none()
    }

    fn review_body(
        &mut self,
        ui: &mut Ui,
        hosts: &[SshRemoteHost],
        docker: &mut DockerPage,
    ) -> Result<Recipe, String> {
        if ui.available_width() < 740.0 {
            self.form(ui, hosts);
            let recipe = self.recipe();
            self.summary(ui, hosts, docker, &recipe);
            return recipe;
        }

        let width = ui.available_width() - ui.spacing().item_spacing.x;
        let summary_width = (width * 0.30).max(240.0);
        ui.horizontal_top(|ui| {
            let recipe = page::column(ui, width - summary_width, 0.0, |ui| {
                self.form(ui, hosts);
                self.recipe()
            });
            page::column(ui, summary_width, 0.0, |ui| {
                self.summary(ui, hosts, docker, &recipe);
            });
            recipe
        })
        .inner
    }
}
