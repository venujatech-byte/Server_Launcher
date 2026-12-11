//! Draws the selected build header and dispatches its detail tabs.

use super::*;

impl Builds {
    pub(super) fn build_details(&mut self, ui: &mut Ui) {
        let Some(index) = self.selected else { return };
        let record = &self.history[index];
        let job = record.job.snapshot();
        egui::Frame::none().fill(page::theme(ui).bg_card).rounding(12.0).inner_margin(12.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(&record.spec.tag).text_style(egui::TextStyle::Heading).strong().color(page::theme(ui).text_primary));
            ui.label(RichText::new(&record.engine_name).small().color(page::theme(ui).text_muted));
            ui.columns(2, |columns| {
                page::tile(&mut columns[0], "Project folder", &record.spec.directory);
                page::tile(&mut columns[1], "Image tag", &record.spec.tag);
            });
            if matches!(job.state, JobState::Queued | JobState::Running) && ui.button("Cancel build").clicked() {
                record.job.cancel();
            }
            ui.horizontal(|ui| {
                page::detail_tab(ui, &mut self.tab, Tab::Dockerfile, "Dockerfile");
                page::detail_tab(ui, &mut self.tab, Tab::Context, "Context");
                page::detail_tab(ui, &mut self.tab, Tab::Log, "Build log");
            });
            let progress = record.progress.lock().unwrap();
            if let Some(id) = &progress.image_id { ui.label(format!("Verified image: {id}")); }
            egui::ScrollArea::vertical().id_salt("docker-build-details")
                .max_height(ui.available_height())
                .stick_to_bottom(self.tab == Tab::Log).show(ui, |ui| {
                    if !job.output.trim().is_empty() { ui.label(job.output.trim()); }
                    match self.tab {
                        Tab::Dockerfile => tab_dockerfile::render(ui, &progress.dockerfile),
                        Tab::Context => tab_context::render(ui, record),
                        Tab::Log => tab_log::render(ui, &progress),
                    }
                });
        });
    }

}
