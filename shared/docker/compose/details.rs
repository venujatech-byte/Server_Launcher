//! Draws the selected Compose project header and dispatches detail tabs.

use super::{dialog_project::blocked_request, transport::capture_with_cancel, *};

impl Compose {
    pub(super) fn details(&mut self, ui: &mut Ui, engine: &Engine, engine_name: &str, stale: bool) {
        page::panel(ui, |ui| {
            let Some(project) = self.selected.as_ref() else {
                ui.label("Open or select a Compose project to review it.");
                return;
            };
            let p = page::theme(ui);
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::Label::new(RichText::new(&project.name).heading().strong()).truncate(),
                )
                .on_hover_text(&project.name);
                if let Some((running, total)) = self
                    .review
                    .as_ref()
                    .and_then(|review| review.as_ref().ok()?.container_counts())
                {
                    let (caption, color) = if total == 0 {
                        ("Not created".into(), p.text_muted)
                    } else if running == 0 {
                        (format!("○ Stopped 0/{total}"), p.text_muted)
                    } else {
                        (
                            format!("● Running {running}/{total}"),
                            if running == total {
                                p.success
                            } else {
                                p.warning
                            },
                        )
                    };
                    chip(ui, &caption, color);
                }
                let host = engine_name
                    .rsplit_once(" · ")
                    .map_or(engine_name, |(name, _)| name);
                ui.scope(|ui| chip(ui, &format!("{}  {host}", crate::lucide::SERVER), p.info))
                    .response
                    .on_hover_text(engine_name);
            });
            egui::Frame::none()
                .fill(p.bg_input)
                .rounding(9.0)
                .inner_margin(5.0)
                .show(ui, |ui| {
                    for file in &project.files {
                        ui.horizontal(|ui| {
                            ui.colored_label(p.text_muted, crate::lucide::FILE_TEXT);
                            crate::docker::ui_kit::copy_value(ui, file, "Copy Compose file path");
                        });
                    }
                });
            self.actions.controls(
                ui,
                engine,
                project,
                stale,
                self.review
                    .as_ref()
                    .and_then(|review| review.as_ref().ok()?.effective_digest),
            );
            self.actions.show_status(ui, engine, project);
            let mut tabs = |ui: &mut Ui| {
                page::detail_tab(ui, &mut self.detail, Detail::Services, "Services");
                page::detail_tab(ui, &mut self.detail, Detail::Config, "Config");
                page::detail_tab(ui, &mut self.detail, Detail::Logs, "Logs");
            };
            let mut review_clicked = false;
            let mut controls = |ui: &mut Ui, reverse: bool| {
                for validate in if reverse {
                    [true, false]
                } else {
                    [false, true]
                } {
                    if validate {
                        let blocked = blocked_request(
                            stale,
                            self.pending_validation.is_some(),
                            "Validation is running.",
                        );
                        if ui
                            .add_enabled(
                                blocked.is_none(),
                                page::focus_button(egui::Button::new(format!(
                                    "{}  Validate config",
                                    crate::lucide::SHIELD
                                ))),
                            )
                            .on_disabled_hover_text(blocked.unwrap_or_default())
                            .clicked()
                        {
                            self.validation = None;
                            let project = project.clone();
                            self.pending_validation = Some(PendingRead::start(ui, engine, move |engine, cancel| {
                                capture_with_cancel(compose_query(&engine, project.docker(&engine, "config").arg("--quiet")),
                                    "Compose could not validate the config. Check the YAML, required variables and related files.", Some(cancel)).map(|_| ())
                            }));
                        }
                    } else {
                        let blocked = blocked_request(
                            stale,
                            self.pending_review.is_some(),
                            "A config review is running.",
                        );
                        if ui
                            .add_enabled(
                                blocked.is_none(),
                                page::focus_button(egui::Button::new(format!(
                                    "{}  Review config",
                                    crate::lucide::EYE
                                ))),
                            )
                            .on_disabled_hover_text(blocked.unwrap_or_default())
                            .clicked()
                        {
                            review_clicked = true;
                        }
                    }
                }
            };
            if ui.available_width() >= 455.0 {
                ui.horizontal(|ui| {
                    tabs(ui);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        controls(ui, true)
                    });
                });
            } else {
                ui.horizontal_wrapped(tabs);
                ui.horizontal_wrapped(|ui| controls(ui, false));
            }
            if review_clicked {
                self.request_review(ui, engine, project.clone());
            }
            match &self.validation {
                Some(Ok(())) => {
                    ui.horizontal(|ui| chip(ui, "Config valid", p.success))
                        .inner
                }
                Some(Err(error)) => {
                    ui.colored_label(p.danger, error);
                }
                None if self.pending_validation.is_some() => {
                    ui.spinner();
                }
                None => {}
            }
            if self.detail == Detail::Logs {
                if let Some(project) = &self.selected {
                    tab_logs::render(ui, &mut self.logs, engine, project, stale);
                }
                return;
            }
            self.logs.close();
            egui::ScrollArea::vertical()
                .id_salt("compose-details")
                .max_height(ui.available_height())
                .show(ui, |ui| match &self.review {
                    Some(Ok(review)) if self.detail == Detail::Config => {
                        tab_config::render(ui, review)
                    }
                    Some(Ok(review)) => tab_services::render(ui, review),
                    Some(Err(error)) => {
                        ui.colored_label(page::theme(ui).danger, error);
                    }
                    None => {
                        ui.spinner();
                    }
                });
        });
    }
}
