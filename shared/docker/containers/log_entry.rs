//! Draw one formatted container log entry and its expandable source text.

use super::log_model::{Level, Line};
use crate::docker::{page, ui_kit::chip};
use egui::{RichText, Ui};

pub(super) fn render(ui: &mut Ui, index: usize, line: &Line, show_context: bool, wrap: bool) {
    let p = page::theme(ui);
    let fill = if line.level == Some(Level::Error) {
        p.bg_card.lerp_to_gamma(p.danger, 0.10)
    } else if index % 2 == 0 {
        p.terminal_bg.lerp_to_gamma(p.bg_card, 0.42)
    } else {
        p.terminal_bg
    };
    egui::Frame::none()
        .fill(fill)
        .rounding(7.0)
        .inner_margin(egui::Margin::symmetric(7.0, 2.0))
        .show(ui, |ui| {
            let id = ui.make_persistent_id(("formatted-log", index, line.time.as_deref()));
            let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
                ui.ctx(),
                id,
                false,
            );
            let icon = if state.is_open() {
                crate::lucide::CHEVRON_DOWN
            } else {
                crate::lucide::CHEVRON_RIGHT
            };
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let expand = ui
                        .add(page::focus_button(egui::Button::new(icon).frame(false)))
                        .on_hover_text("Toggle full log entry");
                    let response = ui
                        .with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            if show_context || line.time.is_some() {
                                let time = line.time.as_deref().unwrap_or("");
                                page::column(ui, 76.0, 0.0, |ui| {
                                    ui.label(
                                        RichText::new(time).monospace().color(p.text_muted),
                                    );
                                });
                            }
                            let (label, color) = match line.level {
                                Some(Level::Info) => ("INFO", p.success),
                                Some(Level::Warn) => ("WARN", p.warning),
                                Some(Level::Error) => ("ERROR", p.danger),
                                _ => (line.postgres_level.as_deref().unwrap_or("LOG"), p.info),
                            };
                            page::column(ui, 46.0, 0.0, |ui| {
                                ui.horizontal(|ui| chip(ui, label, color));
                            });
                            if show_context && ui.available_width() >= 85.0 {
                                let context_width = if line.postgres_level.is_some() {
                                    26.0
                                } else {
                                    (ui.available_width() * 0.25).min(112.0)
                                };
                                page::column(ui, context_width, 0.0, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&line.context)
                                                .monospace()
                                                .color(p.text_muted),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&line.context);
                                });
                            }
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&line.message)
                                        .monospace()
                                        .color(p.log_stdout),
                                )
                                .sense(egui::Sense::click())
                                .wrap_mode(if wrap {
                                    egui::TextWrapMode::Wrap
                                } else {
                                    egui::TextWrapMode::Truncate
                                }),
                            )
                        })
                        .inner;
                    if expand.clicked() || response.clicked() {
                        state.toggle(ui);
                        state.store(ui.ctx());
                    }
                },
            );
            if state.is_open() {
                ui.add(
                    egui::Label::new(RichText::new(&line.raw).monospace())
                        .wrap()
                        .selectable(true),
                );
            }
        });
}
