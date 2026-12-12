//! Show installation progress, bounded output and the stop-after-step control.

use super::*;

impl Run {
    pub(super) fn render(&self, ui: &Ui) -> bool {
        let mut close = false;
        dialog(ui.ctx(), "docker-install-progress", "Docker installation")
            .default_width((ui.ctx().screen_rect().width() - 48.0).clamp(225.0, 620.0))
            .show(ui.ctx(), |ui| {
                dialog_style(ui);
                let p = theme(ui);
                ui.strong(&self.target);
                let finished = matches!(&self.result, Some(Ok(())));
                let completed = if finished {
                    self.total
                } else {
                    self.step.saturating_sub(1)
                };
                ui.add(
                    egui::ProgressBar::new(completed as f32 / self.total as f32).text(
                        if finished {
                            match self.mode {
                                Mode::Engine => "Docker Engine verified".into(),
                                Mode::Cli => "Docker CLI verified".into(),
                            }
                        } else if self.step == 0 {
                            self.title.into()
                        } else {
                            format!("Step {} of {} · {}", self.step, self.total, self.title)
                        },
                    ),
                );
                egui::ScrollArea::vertical()
                    .id_salt("docker-install-output")
                    .max_height((ui.ctx().screen_rect().height() * 0.43).max(100.0))
                    .stick_to_bottom(true)
                    .show(ui, |ui| crate::docker::page::code(ui, &self.output));
                match &self.result {
                    Some(Ok(())) => {
                        let message = match self.mode {
                            Mode::Engine => "Docker Engine is running and verified.",
                            Mode::Cli => "Docker CLI installed and verified.",
                        };
                        ui.colored_label(p.success, message);
                    }
                    Some(Err(error)) => {
                        ui.colored_label(p.warning, error);
                    }
                    None => {}
                }
                if self.result.is_some() {
                    close = ui.button("Close").clicked();
                } else {
                    let canceled = self.cancel.load(Ordering::Acquire);
                    if ui
                        .add_enabled(
                            !canceled,
                            egui::Button::new(if canceled {
                                "Stop requested"
                            } else {
                                "Stop after current step"
                            }),
                        )
                        .on_disabled_hover_text("The installer will stop after the current step.")
                        .clicked()
                    {
                        self.cancel.store(true, Ordering::Release);
                    }
                }
            });
        close
    }
}
