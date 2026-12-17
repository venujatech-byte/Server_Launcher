//! Draw disk usage and the confirmed build-cache cleanup review.

use super::{backend::submit, usage, Maintenance};
use crate::{
    docker::{
        jobs::{JobQueue, JobState},
        page, ui_kit, Engine,
        ui_kit::requests::Read,
    },
    lucide,
};
use egui::{RichText, Ui};
use std::time::Instant;

impl Maintenance {
    pub fn render(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        stale: bool,
        queue: &mut JobQueue,
    ) {
        if !self.open {
            return;
        }
        let target = engine.job_target();
        if self.target.as_ref() != Some(&target) {
            return;
        }
        if let Some(result) = Read::poll(&mut self.pending) {
            self.updated_at = result.is_ok().then(Instant::now);
            self.report = Some(result);
        }
        let cleanup = self.jobs.poll(&target);
        let busy = cleanup.busy;
        let latest = cleanup.latest.map(|job| job.state);
        let refreshing = self.pending.is_some();
        let ctx = ui.ctx();
        let title = "Disk usage and maintenance";
        let mut close = false;
        let mut refresh = false;
        let mut submitted = None;
        ui_kit::form_dialog(ctx, "docker-maintenance", title, 650.0).show(ctx, |ui| {
            page::match_widgets(ui);
            let p = page::theme(ui);
            let heading = |ui: &mut Ui| {
                ui.label(RichText::new(title).size(21.0).strong());
            };
            let mut header_actions = |ui: &mut Ui| {
                actions_row(ui, |ui| {
                    close = ui.add(page::focus_button(button(lucide::X, p.bg_button, p.text_primary)))
                        .on_hover_text("Close dialog").clicked();
                    refresh = ui.add_enabled(!refreshing && !stale, page::focus_button(button(
                        &format!("{}  Refresh usage", lucide::REFRESH_CW), p.bg_button, p.text_primary,
                    )))
                    .on_disabled_hover_text("Wait for the current usage request or engine connection.")
                    .clicked();
                });
            };
            if ui.available_width() >= 480.0 {
                ui.horizontal(|ui| {
                    heading(ui);
                    header_actions(ui);
                });
            } else {
                heading(ui);
                header_actions(ui);
            }
            ui.horizontal_wrapped(|ui| {
                let name = engine_name.rsplit_once(" · ").map_or(engine_name, |(name, _)| name);
                ui.scope(|ui| ui_kit::chip(ui, &format!("{}  {name}", lucide::SERVER), p.info))
                    .response.on_hover_text(engine_name);
                if refreshing {
                    ui.spinner();
                    ui.colored_label(p.text_muted, "Refreshing usage…");
                } else if let Some(when) = self.updated_at {
                    let seconds = when.elapsed().as_secs();
                    let updated = if seconds < 60 {
                        "Updated just now".to_owned()
                    } else {
                        format!("Updated {} min ago", seconds / 60)
                    };
                    ui.colored_label(p.text_muted, updated);
                    ctx.request_repaint_after(std::time::Duration::from_secs(60 - seconds % 60));
                }
            });
            if refresh {
                self.confirm = None;
                self.error = None;
            }

            ui.add_space(5.0);
            // Give the auto-sized form's scroll body its own viewport budget.
            let header_height = ui.next_widget_position().y - ui.max_rect().top();
            let footer_height = ui.spacing().interact_size.y + ui.spacing().item_spacing.y + 5.0;
            let frame_and_screen_padding = 64.0;
            let body_height =
                (ctx.screen_rect().height() - header_height - footer_height - frame_and_screen_padding)
                    .max(48.0);
            let bounds = egui::Rect::from_min_size(
                ui.next_widget_position(),
                egui::vec2(ui.available_width(), body_height),
            );
            let mut body = ui.new_child(egui::UiBuilder::new().max_rect(bounds));
            egui::ScrollArea::vertical()
                .id_salt("maintenance-content")
                .max_height(body_height)
                .min_scrolled_height(48.0)
                .show(&mut body, |ui| {
                    let can_prune = match &self.report {
                        Some(Ok(report)) => {
                            usage::summary(ui, &report.rows);
                            ui.add_space(6.0);
                            usage::table(ui, &report.rows);
                            report.prune_support.is_ok()
                        }
                        Some(Err(error)) => {
                            ui.colored_label(p.danger, error);
                            false
                        }
                        None => false,
                    };
                    let enabled = can_prune && !stale && !busy && !refreshing && !refresh;
                    ui.add_space(6.0);
                    ui_kit::form_section(ui, |ui| {
                        ui.strong("Build cache cleanup");
                        if let Some(state) = latest {
                            let status = match state {
                                JobState::Queued => "Cache cleanup queued.",
                                JobState::Running => "Pruning build cache…",
                                JobState::Succeeded => "Cache cleanup succeeded. Refresh usage for updated totals.",
                                JobState::Failed => "Cache cleanup failed. See Jobs for details.",
                                JobState::Canceled => "Cache cleanup canceled.",
                                JobState::Unknown => "Cleanup outcome unknown. Refresh usage and check Jobs.",
                            };
                            ui.colored_label(p.text_muted, status);
                        }
                        if let Some(Err(reason)) = self.report.as_ref().and_then(|result| result.as_ref().ok()).map(|report| &report.prune_support) {
                            ui.colored_label(p.warning, reason);
                        }
                        if let Some(days) = self.confirm {
                            ui.label(format!("Remove reclaimable cache on the default builder that has not been used in the last {days} days."));
                            ui.colored_label(p.text_muted, "Future builds may take longer.");
                            if let Some(error) = &self.error {
                                ui.colored_label(p.danger, error);
                            }
                            actions_row(ui, |ui| {
                                if ui.add_enabled(enabled, page::focus_button(button("Confirm cache cleanup", p.danger, egui::Color32::WHITE)))
                                    .on_disabled_hover_text("Wait for the engine connection and any cleanup job.").clicked()
                                {
                                    match submit(queue, engine, days) {
                                        Ok(job) => { submitted = Some(job); self.confirm = None; self.error = None; }
                                        Err(error) => self.error = Some(error),
                                    }
                                }
                                if ui.add(button("Back", p.bg_button, p.text_primary)).clicked() {
                                    self.confirm = None;
                                    self.error = None;
                                }
                            });
                        } else {
                            ui.colored_label(p.text_muted, "Review the cleanup before removing build cache.");
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(p.text_muted, "Remove cache older than");
                                egui::ComboBox::from_id_salt("cache-age")
                                    .selected_text(format!("{}  {} days", lucide::CLOCK, self.days))
                                    .show_ui(ui, |ui| {
                                        for days in [1, 7, 14, 30, 90] {
                                            ui.selectable_value(&mut self.days, days, format!("{days} days"));
                                        }
                                        ui.add_space(4.0);
                                        ui.add(egui::DragValue::new(&mut self.days).range(1..=365).suffix(" days"));
                                    });
                                actions_row(ui, |ui| {
                                    if ui.add_enabled(enabled, page::focus_button(page::primary(ui, &format!("{}  Review cleanup", lucide::EYE))))
                                        .on_disabled_hover_text("An online Buildx engine and a current disk usage report are required.").clicked()
                                    {
                                        self.confirm = Some(self.days);
                                    }
                                });
                            });
                        }
                    });
                });
            ui.advance_cursor_after_rect(body.min_rect());
            ui.add_space(5.0);
            actions_row(ui, |ui| {
                close |= ui.add(page::focus_button(button("Close", p.bg_button, p.text_primary))).clicked();
            });
            close |= ui.input(|input| input.key_pressed(egui::Key::Escape));
        });
        if let Some(job) = submitted {
            self.jobs.push(job);
        }
        if close {
            self.close();
        } else if refresh {
            self.request(ui, engine);
        }
    }
}

fn button(label: &str, fill: egui::Color32, text: egui::Color32) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).color(text))
        .fill(fill)
        .stroke(egui::Stroke::NONE)
        .rounding(100.0)
}

fn actions_row(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
        egui::Layout::right_to_left(egui::Align::Center),
        draw,
    );
}
