//! Draws the Compose project confirmation and the reviewed mutation scope.

use super::*;
use super::backend::enqueue;
use crate::docker::page;
use egui::{RichText, Ui};
use crate::lucide;

impl Actions {
    pub fn show_confirm(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        stale: bool,
    ) {
        let Some(confirm) = &mut self.confirm else {
            return;
        };
        if let Some(result) = Read::poll(&mut confirm.check) {
            confirm.result = Some(result);
        }

        let action = confirm.action;
        let label = action.label();
        let title = format!("{label} Compose project");
        let icon = match action {
            Action::Up => lucide::PLAY_FILLED,
            Action::Stop => lucide::STOP_FILLED,
            Action::Restart => lucide::REFRESH_CW,
            Action::Down => lucide::POWER,
            Action::Build => lucide::BOX,
            Action::Pull => lucide::DOWNLOAD,
        };
        let p = page::theme(ui);
        let destructive = matches!(action, Action::Stop | Action::Down);
        let ctx = ui.ctx();
        let width = crate::docker::ui_kit::form_width(ctx, 350.0);
        let mut dismiss = false;
        let mut queued = None;

        page::dialog(ctx, "compose-action-confirm", &title)
            .title_bar(false)
            .default_width(width)
            .default_height(0.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(p.bg_card)
                    .rounding(12.0)
                    .inner_margin(12.0),
            )
            .show(ctx, |ui| {
                page::match_widgets(ui);
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.colored_label(if destructive { p.danger } else { p.info }, icon);
                    ui.label(RichText::new(&title).heading().strong());
                });

                let allowed = egui::ScrollArea::vertical()
                    .max_height((ctx.screen_rect().height() - 100.0).max(32.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new(engine_name).small().color(p.text_muted));
                        let project = &confirm.project;
                        page::code(
                            ui,
                            &format!(
                                "{}\n{}\n{}",
                                project.name,
                                project.directory,
                                project.files.join("\n")
                            ),
                        );

                        let allowed = match &confirm.result {
                            Some(Ok(resources)) => {
                                list_resource(
                                    ui,
                                    "Containers",
                                    resources
                                        .containers
                                        .iter()
                                        .map(|row| row.name.trim_start_matches('/')),
                                );
                                let needs_reuse = resources.needs_reuse();
                                if action == Action::Down || needs_reuse {
                                    list_resource(
                                        ui,
                                        "Named volumes",
                                        resources.volumes.iter().map(String::as_str),
                                    );
                                    list_resource(
                                        ui,
                                        "Networks",
                                        resources.networks.iter().map(String::as_str),
                                    );
                                }
                                if action == Action::Down && !resources.containers.is_empty() {
                                    dialog_down::render(ui, &mut confirm.options);
                                }
                                if action == Action::Up && needs_reuse {
                                    dialog_up::render(ui, &mut confirm.options);
                                }
                                if action.needs_containers() && resources.containers.is_empty() {
                                    ui.label("No verified containers belong to this project.");
                                    false
                                } else {
                                    action != Action::Up || !needs_reuse || confirm.options.reuse
                                }
                            }
                            Some(Err(error)) => {
                                ui.colored_label(p.danger, error);
                                false
                            }
                            None => {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label("Checking project identity…");
                                });
                                false
                            }
                        };
                        if let Some(error) = &confirm.error {
                            ui.colored_label(p.danger, error);
                        }
                        if stale {
                            ui.colored_label(p.warning, "Wait for the engine connection.");
                        }
                        allowed
                    })
                    .inner;

                ui.add_space(4.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 26.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        let button = egui::Button::new(RichText::new(label).strong().color(
                            if destructive {
                                egui::Color32::WHITE
                            } else {
                                p.accent_text
                            },
                        ))
                        .fill(if destructive { p.danger } else { p.accent })
                        .stroke(egui::Stroke::NONE)
                        .rounding(6.0)
                        .min_size(egui::vec2(66.0, 26.0));
                        if ui
                            .add_enabled(allowed && !stale, page::focus_button(button))
                            .on_disabled_hover_text(
                                "Confirm the project identity and wait for the engine connection.",
                            )
                            .clicked()
                        {
                            match enqueue(engine, queue, confirm) {
                                Ok(job) => {
                                    queued = Some(job);
                                    dismiss = true;
                                }
                                Err(error) => confirm.error = Some(error),
                            }
                        }
                        dismiss |= ui
                            .add(page::focus_button(
                                egui::Button::new(RichText::new("Cancel").color(p.text_secondary))
                                    .fill(p.bg_button)
                                    .stroke(egui::Stroke::NONE)
                                    .rounding(6.0)
                                    .min_size(egui::vec2(66.0, 26.0)),
                            ))
                            .clicked()
                            || ui.input(|input| input.key_pressed(egui::Key::Escape));
                    },
                );
            });
        if let Some(job) = queued {
            self.records.entry(engine.job_target()).or_default()
                .insert(confirm.project.clone(), Record { job, pending: true });
        }
        if dismiss {
            self.close();
        }
    }
}

fn list_resource<'a>(ui: &mut Ui, label: &str, names: impl Iterator<Item = &'a str>) {
    let names = names.collect::<Vec<_>>();
    if !names.is_empty() {
        ui.label(
            RichText::new(format!("{label}: {}", names.join(", ")))
                .color(page::theme(ui).text_secondary),
        );
    }
}
