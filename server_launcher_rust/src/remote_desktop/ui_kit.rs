//! Shared UI kit for the "Edit Remote PC" dialog.
//!
//! Surfaces are deliberately borderless: separation comes from tonal fills,
//! spacing and radius only. The exception is the 2px keyboard focus ring.

use crate::theme::ThemePalette;
use egui::{
    Color32, Frame, Key, Label, Rect, Response, RichText, Rounding, Sense, Stroke, TextStyle, Ui,
    Vec2, WidgetText,
};

const CARD_RADIUS: f32 = 12.0;
const CONTROL_RADIUS: f32 = 9.0;
const FIELD_HEIGHT: f32 = 33.0;

pub(crate) fn focus_ring(
    ui: &Ui,
    palette: &ThemePalette,
    response: &Response,
    rect: Rect,
    radius: f32,
) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            Rounding::same(radius + 2.0),
            Stroke::new(2.0_f32, palette.accent),
        );
        if response.gained_focus() { response.scroll_to_me(None); }
    }
}

/// Card surface: 14px radius, 16px inner padding, fill only.
pub(crate) fn card_frame(palette: &ThemePalette) -> Frame {
    Frame::none()
        .fill(palette.bg_card)
        .rounding(Rounding::same(CARD_RADIUS))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::same(16.0))
}

/// 26px accent icon chip followed by a compact semibold title at `title_size`.
fn card_header(
    ui: &mut Ui,
    icon: &str,
    title: &str,
    title_size: f32,
    chevron: Option<bool>,
    palette: &ThemePalette,
) {
    ui.horizontal(|ui| {
        let (chip_rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
        ui.painter().rect_filled(
            chip_rect,
            Rounding::same(7.0),
            Color32::from_rgba_unmultiplied(
                palette.accent.r(),
                palette.accent.g(),
                palette.accent.b(),
                38,
            ),
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(chip_rect), |ui| {
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new(icon)
                        .size(12.0)
                        .color(palette.accent)
                        .strong(),
                );
            });
        });

        ui.add_space(8.0);
        ui.label(
            RichText::new(title)
                .size(title_size)
                .strong()
                .color(palette.text_primary),
        );

        if let Some(is_open) = chevron {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(if is_open {
                        crate::lucide::CHEVRON_DOWN
                    } else {
                        crate::lucide::CHEVRON_RIGHT
                    })
                    .size(12.0)
                    .color(palette.text_muted),
                );
            });
        }
    });
}

/// Standard card with a header and 10px gap before its contents.
pub(crate) fn card<R>(
    ui: &mut Ui,
    palette: &ThemePalette,
    icon: &str,
    title: &str,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let width = ui.available_width();
    card_frame(palette)
        .show(ui, |ui| {
            ui.set_width(width - 32.0);
            card_header(ui, icon, title, 11.0, None, palette);
            ui.add_space(10.0);
            contents(ui)
        })
        .inner
}

/// Compact borderless strip used for service actions and auto-detection.
pub(crate) fn strip_card<R>(
    ui: &mut Ui,
    palette: &ThemePalette,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let width = ui.available_width();
    Frame::none()
        .fill(palette.bg_card)
        .rounding(Rounding::same(CARD_RADIUS))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::symmetric(12.0, 12.0))
        .show(ui, |ui| {
            ui.set_width(width - 24.0);
            contents(ui)
        })
        .inner
}

/// Collapsible card. `open` is toggled by clicking the header.
pub(crate) fn collapsible_card<R>(
    ui: &mut Ui,
    palette: &ThemePalette,
    icon: &str,
    title: &str,
    open: &mut bool,
    contents: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let mut result = None;
    let width = ui.available_width();
    card_frame(palette).show(ui, |ui| {
        ui.set_width(width - 32.0);
        let width = ui.available_width();
        let (header_rect, header_response) =
            ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click());
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(header_rect), |ui| {
            // Non-obvious: collapsible headers were Button-styled before the
            // restyle, so keep them at 11.5 rather than the card-title 12.
            card_header(ui, icon, title, 11.0, Some(*open), palette);
        });
        let toggled = header_response.clicked()
            || (header_response.has_focus() && ui.input(|input| input.key_pressed(Key::Enter)));
        if toggled {
            *open = !*open;
            ui.ctx().request_repaint();
        }
        focus_ring(ui, palette, &header_response, header_rect, 8.0);
        if *open {
            ui.add_space(12.0);
            result = Some(contents(ui));
        }
    });
    result
}

/// 11px label above a field. Required fields get a blue asterisk.
pub(crate) fn field_label(ui: &mut Ui, label: &str, required: bool, palette: &ThemePalette) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(label)
                    .size(11.0)
                    .color(palette.text_secondary),
            );
            if required {
                ui.label(RichText::new("*").size(11.0).strong().color(palette.accent));
            }
        });
    });
}

/// Muted hint using the default Small size, 6px below its field.
pub(crate) fn hint(ui: &mut Ui, palette: &ThemePalette, text: &str) {
    ui.add_space(5.0);
    ui.label(RichText::new(text).size(11.0).color(palette.text_muted));
}

/// Muted one-line status used in service strips and port suggestions.
pub(crate) fn status_line(ui: &mut Ui, palette: &ThemePalette, text: &str) {
    ui.label(RichText::new(text).small().color(palette.text_muted));
}

/// 33px single-line input with 12px horizontal padding.
pub(crate) fn text_field(
    ui: &mut Ui,
    text: &mut String,
    placeholder: &str,
    password: bool,
    palette: &ThemePalette,
) -> Response {
    text_field_with_disabled_style(
        ui,
        text,
        placeholder,
        password,
        palette,
        palette.bg_subtle,
        palette.text_muted,
    )
}

pub(crate) fn text_field_with_disabled_style(
    ui: &mut Ui,
    text: &mut String,
    placeholder: &str,
    password: bool,
    palette: &ThemePalette,
    disabled_fill: Color32,
    disabled_text: Color32,
) -> Response {
    let enabled = ui.is_enabled();
    let fill = if enabled {
        palette.bg_input
    } else {
        disabled_fill
    };
    let value_color = if enabled {
        palette.text_primary
    } else {
        disabled_text
    };
    let hint_color = palette.text_muted;
    let width = ui.available_width().max(80.0);
    let frame = Frame::none()
        .fill(fill)
        .rounding(Rounding::same(CONTROL_RADIUS))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::symmetric(12.0, 4.0));
    let field = frame.show(ui, |ui| {
        let mut edit = egui::TextEdit::singleline(text)
            .frame(false)
            .hint_text(RichText::new(placeholder).color(hint_color))
            .text_color(value_color)
            .desired_width((width - 24.0).max(20.0))
            .vertical_align(egui::Align::Center)
            .min_size(Vec2::new(0.0, 18.0));
        if password {
            edit = edit.password(true);
        }
        ui.add(edit)
    });

    field.inner
}

fn apply_control_visuals(ui: &mut Ui, fill: Color32, text_color: Color32) {
    ui.visuals_mut().widgets.inactive.bg_fill = fill;
    ui.visuals_mut().widgets.hovered.bg_fill = fill;
    ui.visuals_mut().widgets.active.bg_fill = fill;
    ui.visuals_mut().widgets.inactive.weak_bg_fill = fill;
    ui.visuals_mut().widgets.hovered.weak_bg_fill = fill;
    ui.visuals_mut().widgets.active.weak_bg_fill = fill;
    ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
    ui.visuals_mut().widgets.hovered.bg_stroke = Stroke::NONE;
    ui.visuals_mut().widgets.active.bg_stroke = Stroke::NONE;
    ui.visuals_mut().widgets.inactive.rounding = Rounding::same(CONTROL_RADIUS);
    ui.visuals_mut().widgets.hovered.rounding = Rounding::same(CONTROL_RADIUS);
    ui.visuals_mut().widgets.active.rounding = Rounding::same(CONTROL_RADIUS);
    ui.visuals_mut().widgets.inactive.fg_stroke = Stroke::new(1.0_f32, text_color);
    ui.visuals_mut().widgets.hovered.fg_stroke = Stroke::new(1.0_f32, text_color);
    ui.visuals_mut().widgets.active.fg_stroke = Stroke::new(1.0_f32, text_color);
}

/// Label + dropdown field with a #252833 surface.
pub(crate) fn select_field<T>(
    ui: &mut Ui,
    palette: &ThemePalette,
    label: &str,
    value: &mut T,
    items: &[(T, &str)],
    field_hint: Option<&str>,
) -> Response
where
    T: Clone + PartialEq,
{
    field_label(ui, label, false, palette);
    let selected = items
        .iter()
        .find(|(candidate, _)| candidate == &*value)
        .map_or("Custom", |(_, title)| *title);
    let response = ui
        .scope(|ui| {
            let enabled = ui.is_enabled();
            let fill = if enabled {
                palette.bg_button
            } else {
                palette.bg_subtle
            };
            let text_color = if enabled {
                palette.text_primary
            } else {
                palette.text_muted
            };
            apply_control_visuals(ui, fill, text_color);
            ui.spacing_mut().interact_size.y = FIELD_HEIGHT;
            let output = egui::ComboBox::from_id_salt(label)
                .selected_text(RichText::new(selected).color(text_color))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for (candidate, title) in items {
                        ui.selectable_value(value, candidate.clone(), *title);
                    }
                });
            output.response
        })
        .inner;
    focus_ring(ui, palette, &response, response.rect, CONTROL_RADIUS);
    if let Some(text) = field_hint {
        hint(ui, palette, text);
    }
    response
}

/// Numeric field used for ports and dimensions.
pub(crate) fn drag_field<T>(
    ui: &mut Ui,
    palette: &ThemePalette,
    label: &str,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
    prefix: &str,
    required: bool,
    suffix: Option<&str>,
) -> Response
where
    T: egui::emath::Numeric,
{
    field_label(ui, label, required, palette);
    let enabled = ui.is_enabled();
    let fill = if enabled {
        palette.bg_input
    } else {
        palette.bg_subtle
    };
    let text_color = if enabled {
        palette.text_primary
    } else {
        palette.text_muted
    };
    let response = ui
        .scope(|ui| {
            apply_control_visuals(ui, fill, text_color);
            let width = ui.available_width();
            let response = ui.add_sized(
                [width, FIELD_HEIGHT],
                egui::DragValue::new(value).range(range).prefix(prefix),
            );
            focus_ring(ui, palette, &response, response.rect, CONTROL_RADIUS);
            response
        })
        .inner;
    if let Some(text) = suffix {
        hint(ui, palette, text);
    }
    response
}

/// 32x18 switch with a 14px knob and a label to its right.
pub(crate) fn switch(
    ui: &mut Ui,
    on: &mut bool,
    label: &str,
    helper: Option<&str>,
    palette: &ThemePalette,
) -> Response {
    let track = Vec2::new(32.0, 18.0);
    let enabled = ui.is_enabled();
    let (track_fill, knob_fill) = if !enabled {
        (palette.bg_subtle, palette.text_muted)
    } else if *on {
        (palette.accent, palette.accent_text)
    } else {
        (palette.bg_button_hover, palette.text_secondary)
    };
    let knob_radius = 7.0;
    let label_color = if enabled {
        palette.text_secondary
    } else {
        palette.text_muted
    };
    let hint_color = palette.text_muted;
    let row_width = ui.available_width();
    let response = ui
        .allocate_ui_with_layout(
            Vec2::new(row_width, 29.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let (rect, mut switch_response) = ui.allocate_exact_size(track, Sense::click());
                if switch_response.clicked()
                    || (switch_response.has_focus()
                        && ui.input(|input| input.key_pressed(Key::Enter)))
                {
                    *on = !*on;
                    switch_response.mark_changed();
                    ui.ctx().request_repaint();
                }
                let track_fill = if enabled && switch_response.hovered() {
                    track_fill.gamma_multiply(0.88)
                } else {
                    track_fill
                };
                ui.painter()
                    .rect_filled(rect, Rounding::same(9.0), track_fill);
                let knob_x = if *on {
                    rect.max.x - 2.0 - knob_radius
                } else {
                    rect.min.x + 2.0 + knob_radius
                };
                ui.painter().circle_filled(
                    egui::pos2(knob_x, rect.center().y),
                    knob_radius,
                    knob_fill,
                );
                focus_ring(ui, palette, &switch_response, rect, 10.0);
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new(label).color(label_color)).wrap());
                switch_response
            },
        )
        .inner;
    if let Some(text) = helper {
        ui.horizontal_top(|ui| {
            ui.add_space(track.x + 8.0);
            ui.add(Label::new(RichText::new(text).size(11.0).color(hint_color)).wrap());
        });
    }
    response
}

/// Static section heading with a padded body.
pub(crate) fn section<R>(
    ui: &mut Ui,
    palette: &ThemePalette,
    label: &str,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 35.0), Sense::hover());
    let enabled = ui.is_enabled();
    let fill = if enabled {
        palette.bg_main
    } else {
        palette.bg_subtle
    };
    ui.painter()
        .rect_filled(rect, Rounding::same(CONTROL_RADIUS), fill);
    ui.allocate_new_ui(
        egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(12.0, 0.0))),
        |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).size(11.5).strong().color(if enabled {
                    palette.text_primary
                } else {
                    palette.text_muted
                }));
            });
        },
    );
    ui.add_space(8.0);
    Frame::none()
        .fill(fill)
        .rounding(Rounding::same(CONTROL_RADIUS))
        .inner_margin(egui::Margin::same(10.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui)
        })
        .inner
}

/// Two equal columns when the card has at least 440px of content width.
pub(crate) fn two_fields<A, B>(
    ui: &mut Ui,
    first: impl FnOnce(&mut Ui) -> A,
    second: impl FnOnce(&mut Ui) -> B,
) -> (A, B) {
    let width = ui.available_width();
    if width + 32.0 < 440.0 {
        let a = first(ui);
        ui.add_space(12.0);
        let b = second(ui);
        return (a, b);
    }

    let gap = 14.0;
    let column = (width - gap) / 2.0;
    let mut a_result = None;
    let mut b_result = None;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_ui_with_layout(
            Vec2::new(column, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(column);
                a_result = Some(first(ui));
            },
        );
        let (gap_rect, _) = ui.allocate_exact_size(Vec2::new(gap, 1.0), Sense::hover());
        let _ = gap_rect;
        ui.allocate_ui_with_layout(
            Vec2::new(column, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(column);
                b_result = Some(second(ui));
            },
        );
    });
    (
        a_result.expect("first column closure ran"),
        b_result.expect("second column closure ran"),
    )
}

fn button(
    ui: &mut Ui,
    palette: &ThemePalette,
    text: impl Into<WidgetText>,
    fill: Color32,
    text_color: Color32,
) -> Response {
    let enabled = ui.is_enabled();
    ui.add_enabled(
        enabled,
        egui::Button::new(text.into().color(if enabled {
            text_color
        } else {
            palette.text_muted
        }))
        .fill(if enabled { fill } else { palette.bg_subtle })
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(CONTROL_RADIUS))
        .min_size(Vec2::new(72.0, 29.0)),
    )
}

pub(crate) fn secondary_button(
    ui: &mut Ui,
    text: impl Into<WidgetText>,
    palette: &ThemePalette,
) -> Response {
    button(ui, palette, text, palette.bg_button, palette.text_primary)
}

pub(crate) fn destructive_button(
    ui: &mut Ui,
    text: impl Into<WidgetText>,
    palette: &ThemePalette,
) -> Response {
    button(ui, palette, text, palette.danger_subtle, palette.danger)
}

pub(crate) fn compact_button_widget_enabled(
    palette: &ThemePalette,
    text: impl Into<WidgetText>,
    enabled: bool,
) -> egui::Button<'static> {
    egui::Button::new(text.into().color(if enabled {
        palette.text_primary
    } else {
        palette.text_muted
    }))
    .fill(if enabled {
        palette.bg_button
    } else {
        palette.bg_subtle
    })
    .stroke(Stroke::NONE)
    .rounding(Rounding::same(CONTROL_RADIUS))
    .min_size(Vec2::new(88.0, 29.0))
}

pub(crate) fn compact_button(
    ui: &mut Ui,
    text: impl Into<WidgetText>,
    palette: &ThemePalette,
) -> Response {
    let enabled = ui.is_enabled();
    ui.add_enabled(
        enabled,
        compact_button_widget_enabled(palette, text, enabled),
    )
}

/// Status of a connection test. `None` leaves the status slot empty.
pub(crate) enum TestStatus<'a> {
    None,
    Untested,
    Checking,
    Unavailable(&'a str),
    Success(String),
    Failure { text: String, tooltip: String },
}

/// Secondary test button plus an optional one-line monospace status.
pub(crate) fn test_status(
    ui: &mut Ui,
    palette: &ThemePalette,
    button_text: WidgetText,
    enabled: bool,
    status: TestStatus<'_>,
    on_test: impl FnOnce(),
) {
    let enabled = enabled && ui.is_enabled();
    ui.horizontal_wrapped(|ui| {
        let response = ui.add_enabled(
            enabled,
            egui::Button::new(button_text.color(if enabled {
                palette.text_primary
            } else {
                palette.text_muted
            }))
            .fill(if enabled {
                palette.bg_button
            } else {
                palette.bg_subtle
            })
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(CONTROL_RADIUS))
            .min_size(Vec2::new(140.0, 29.0)),
        );
        if response.clicked() {
            on_test();
        }
        focus_ring(ui, palette, &response, response.rect, CONTROL_RADIUS);
        let (dot_color, text, text_color, tooltip) = match status {
            TestStatus::None => return,
            TestStatus::Checking => (
                palette.warning,
                "Testing…".to_owned(),
                palette.text_muted,
                None,
            ),
            TestStatus::Untested => (
                palette.success,
                "Ready to register".to_owned(),
                palette.text_muted,
                None,
            ),
            TestStatus::Unavailable(reason) => {
                (palette.warning, reason.to_owned(), palette.warning, None)
            }
            TestStatus::Success(message) => (
                palette.success,
                message.clone(),
                palette.success,
                Some(message),
            ),
            TestStatus::Failure { text, tooltip } => {
                (palette.danger, text, palette.danger, Some(tooltip))
            }
        };
        ui.label(RichText::new("●").size(9.0).color(dot_color));
        let response =
            ui.add(Label::new(RichText::new(text).size(11.0).monospace().color(text_color)).wrap());
        if let Some(tip) = tooltip {
            response.on_hover_text(tip);
        }
    });
}

/// Paint a 6px fading overlay scrollbar for a hidden egui scroll area.
pub(crate) fn paint_overlay_scrollbar(
    ui: &Ui,
    palette: &ThemePalette,
    output: &egui::containers::scroll_area::ScrollAreaOutput<()>,
) {
    let viewport = output.inner_rect;
    let content_height = output.content_size.y;
    let view_height = viewport.height();
    if content_height <= view_height + 1.0 || view_height <= 0.0 {
        return;
    }
    for step in 0..10 {
        let alpha = (150.0 * (1.0 - step as f32 / 10.0)) as u8;
        let top = Rect::from_min_max(
            egui::pos2(viewport.left(), viewport.top() + step as f32),
            egui::pos2(viewport.right(), viewport.top() + step as f32 + 1.0),
        );
        let bottom = Rect::from_min_max(
            egui::pos2(viewport.left(), viewport.bottom() - step as f32 - 1.0),
            egui::pos2(viewport.right(), viewport.bottom() - step as f32),
        );
        let fade = Color32::from_rgba_unmultiplied(
            palette.bg_main.r(),
            palette.bg_main.g(),
            palette.bg_main.b(),
            alpha,
        );
        ui.painter().rect_filled(top, 0.0, fade);
        ui.painter().rect_filled(bottom, 0.0, fade);
    }

    let track = Rect::from_min_max(
        egui::pos2(viewport.right() - 10.0, viewport.top()),
        egui::pos2(viewport.right() - 4.0, viewport.bottom()),
    );
    let max_offset = (content_height - view_height).max(1.0);
    let thumb_height =
        ((view_height / content_height) * view_height).clamp(28.0, view_height.max(28.0));
    let progress = (output.state.offset.y / max_offset).clamp(0.0, 1.0);
    let thumb = Rect::from_min_size(
        egui::pos2(
            track.left(),
            viewport.top() + progress * (view_height - thumb_height),
        ),
        Vec2::new(6.0, thumb_height),
    );

    let pointer_over_track = ui.input(|input| {
        input
            .pointer
            .latest_pos()
            .is_some_and(|position| track.contains(position))
    });
    let fade = ui
        .ctx()
        .animate_bool_responsive(output.id, pointer_over_track);
    let color = if pointer_over_track {
        palette.text_secondary
    } else {
        palette.bg_button_hover
    };
    let alpha = 0.15 + 0.85 * fade;
    ui.painter().rect_filled(
        thumb,
        Rounding::same(3.0),
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), (255.0 * alpha) as u8),
    );
}

pub(crate) const DIALOG_MARGIN: f32 = 16.0;

pub(crate) fn dialog_frame(palette: &ThemePalette) -> Frame {
    Frame::none()
        .fill(palette.bg_main)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(14.0))
        .shadow(egui::epaint::Shadow {
            offset: egui::vec2(0.0, 4.0),
            blur: 16.0,
            spread: 0.0,
            color: Color32::from_black_alpha(120),
        })
        .inner_margin(egui::Margin::same(DIALOG_MARGIN))
}

pub(crate) fn apply_dialog_style(ui: &mut Ui, palette: &ThemePalette) {
    *ui.visuals_mut() = palette.egui_visuals();
    apply_text_styles(ui);
    ui.spacing_mut().item_spacing = egui::vec2(8.0, 5.0);
    ui.spacing_mut().interact_size.y = 29.0;
    ui.spacing_mut().button_padding = egui::vec2(9.0, 4.0);
    let widgets = &mut ui.visuals_mut().widgets;
    for widget in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active] {
        widget.bg_stroke = Stroke::NONE;
        widget.rounding = Rounding::same(CONTROL_RADIUS);
    }
}

/// Apply the dialog's compact base text sizes to a `Ui`.
pub(crate) fn apply_text_styles(ui: &mut Ui) {
    ui.style_mut()
        .text_styles
        .insert(TextStyle::Body, egui::FontId::proportional(11.0));
    ui.style_mut()
        .text_styles
        .insert(TextStyle::Button, egui::FontId::proportional(10.5));
    ui.style_mut()
        .text_styles
        .insert(TextStyle::Small, egui::FontId::proportional(10.0));
    ui.style_mut()
        .text_styles
        .insert(TextStyle::Monospace, egui::FontId::monospace(11.0));
}

pub(crate) fn segmented_track(palette: &ThemePalette) -> Frame {
    Frame::none()
        .fill(palette.bg_input)
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::same(4.0))
}

pub(crate) fn segmented_tab(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    width: f32,
    label: &str,
    count: usize,
    active: bool,
) -> egui::Response {
    let color = if active {
        palette.accent_text
    } else {
        palette.text_secondary
    };
    let response = ui.add_sized(
        [width, 28.0],
        egui::Button::new("")
            .fill(if active {
                palette.accent
            } else {
                Color32::TRANSPARENT
            })
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(8.0)),
    );
    let accessible_name = if count > 0 {
        format!("{label} ({count})")
    } else {
        label.to_owned()
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            active,
            &accessible_name,
        )
    });
    let painter = ui
        .painter()
        .with_clip_rect(ui.clip_rect().intersect(response.rect));
    let mut job = egui::text::LayoutJob::simple_singleline(
        label.to_owned(), egui::FontId::proportional(11.0), color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width((width - 8.0).max(0.0));
    let text = painter.layout_job(job);
    let count_text =
        painter.layout_no_wrap(count.to_string(), egui::FontId::proportional(10.0), color);
    let badge_width = (count_text.size().x + 8.0).max(15.0);
    let show_badge = count > 0 && text.size().x + badge_width + 9.0 <= width;
    let group_width = text.size().x + if show_badge { badge_width + 5.0 } else { 0.0 };
    let center = response.rect.center();
    let left = center.x - group_width / 2.0;
    let label_pos = egui::pos2(left, center.y - text.size().y / 2.0);
    let label_right = left + text.size().x;
    painter.galley(label_pos, text, color);
    if show_badge {
        let badge = egui::Rect::from_center_size(
            egui::pos2(label_right + 5.0 + badge_width / 2.0, center.y),
            egui::vec2(badge_width, 15.0),
        );
        let fill = if active {
            Color32::from_white_alpha(36)
        } else {
            palette.bg_button
        };
        painter.rect_filled(badge, 8.0, fill);
        painter.galley(badge.center() - count_text.size() / 2.0, count_text, color);
    }
    focus_ring(ui, palette, &response, response.rect, 9.0);
    response.on_hover_text(accessible_name)
}
