//! Draw one formatted container log entry and its expandable source text.

use super::log_model::{Level, Line};
use crate::docker::{page, ui_kit::chip};
use egui::{RichText, TextStyle, TextWrapMode, Ui};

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
            let (label, color) = match line.level {
                Some(Level::Info) => ("INFO", p.success),
                Some(Level::Warn) => ("WARN", p.warning),
                Some(Level::Error) => ("ERROR", p.danger),
                _ => (line.postgres_level.as_deref().unwrap_or("LOG"), p.info),
            };

            // Measure the wrapped line before positioning the badge and arrow.
            // A timestamp never wraps and empty context takes no column.
            let mono = |text: &str, tint, mode, width| {
                egui::WidgetText::from(RichText::new(text).monospace().color(tint)).into_galley(
                    ui,
                    Some(mode),
                    width,
                    TextStyle::Monospace,
                )
            };
            let gap = ui.spacing().item_spacing.x;
            let arrow = 20.0;
            let badge = ui
                .painter()
                .layout_no_wrap(label.into(), TextStyle::Small.resolve(ui.style()), color)
                .size()
                + egui::vec2(12.0, 4.0);
            let mut room = ui.available_width() - arrow - badge.x - 2.0 * gap;
            let stamp = line.time.as_deref().map(|time| {
                let text = mono(time, p.text_muted, TextWrapMode::Extend, f32::INFINITY);
                room -= text.size().x + gap;
                text
            });
            let context = (show_context && !line.context.is_empty() && room >= 85.0).then(|| {
                let text = mono(
                    &line.context,
                    p.text_muted,
                    TextWrapMode::Truncate,
                    (room * 0.25).min(112.0),
                );
                room -= text.size().x + gap;
                text
            });
            let mode = if wrap {
                TextWrapMode::Wrap
            } else {
                TextWrapMode::Truncate
            };
            let message = mono(&line.message, p.log_stdout, mode, room.max(1.0));
            let height = ui
                .spacing()
                .interact_size
                .y
                .max(badge.y)
                .max(message.size().y);
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), height),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let expand = ui
                        .add_sized(
                            [arrow, height],
                            page::focus_button(egui::Button::new(icon).frame(false)),
                        )
                        .on_hover_text("Toggle full log entry");
                    let response = ui
                        .with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            if let Some(stamp) = stamp {
                                ui.label(stamp);
                            }
                            chip(ui, label, color);
                            if let Some(context) = context {
                                ui.label(context).on_hover_text(&line.context);
                            }
                            ui.add(egui::Label::new(message).sense(egui::Sense::click()))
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
