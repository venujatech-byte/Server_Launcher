//! Docker dialogs and form controls.

use super::{chip, focus_button, match_widgets, theme, theme_for};
use crate::remote_desktop::ui_kit;
use egui::{Frame, RichText, Ui};

fn dialog_palette(ctx: &egui::Context) -> crate::theme::ThemePalette {
    ctx.data(|data| data.get_temp(egui::Id::new("docker-dialog-theme")))
        .unwrap_or_else(|| crate::theme::ThemeMode::default().palette())
}

pub(in crate::docker) fn dialog(ctx: &egui::Context, id: &'static str, title: &str) -> egui::Window<'static> {
    let id = egui::Id::new(id);
    crate::modals::modal_backdrop(ctx, id);
    egui::Window::new(RichText::new(title).size(14.0).strong())
        .id(id)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .default_pos(ctx.screen_rect().center())
        .pivot(egui::Align2::CENTER_CENTER)
        .frame(ui_kit::dialog_frame(&dialog_palette(ctx)))
}

pub(in crate::docker) fn dialog_style(ui: &mut Ui) {
    let palette = dialog_palette(ui.ctx());
    ui_kit::apply_dialog_style(ui, &palette);
    for font in ui.style_mut().text_styles.values_mut() {
        font.size = font.size.max(11.0);
    }
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.weak_bg_fill = palette.bg_button;
    widgets.hovered.weak_bg_fill = palette.bg_button_hover;
    widgets.active.weak_bg_fill = palette.accent;
    widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, palette.accent);
}

pub(in crate::docker) fn form_dialog(
    ctx: &egui::Context,
    id: &'static str,
    title: &str,
    max_width: f32,
) -> egui::Window<'static> {
    let width = form_width(ctx, max_width);
    dialog(ctx, id, title)
        .title_bar(false)
        .default_width(width)
        .min_width(width)
        .max_width(width)
        .default_height(0.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .frame(
            ui_kit::dialog_frame(&dialog_palette(ctx))
                .fill(theme_for(ctx).bg_main)
                .rounding(18.0)
                .inner_margin(16.0),
        )
}

pub(in crate::docker) fn form_width(ctx: &egui::Context, width: f32) -> f32 {
    (ctx.screen_rect().width() - 44.0).clamp(220.0, width)
}

pub(in crate::docker) fn form_header(
    ui: &mut Ui,
    title: &str,
    engine: &str,
    closable: bool,
) -> bool {
    match_widgets(ui);
    ui.set_width(ui.available_width());
    let engine_label = engine.rsplit_once(" · ").map_or(engine, |(name, _)| name);
    let closed = ui
        .horizontal(|ui| {
            let title_width = (ui.available_width() - 42.0).max(0.0);
            ui.vertical(|ui| {
                ui.set_max_width(title_width);
                ui.add(egui::Label::new(RichText::new(title).heading().strong()).truncate());
                ui.scope(|ui| {
                    chip(
                        ui,
                        &format!("{}  {engine_label}", crate::lucide::SERVER),
                        theme(ui).info,
                    )
                })
                .response
                .on_hover_text(engine);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled(closable, focus_button(egui::Button::new(crate::lucide::X)))
                    .on_hover_text("Close dialog")
                    .on_disabled_hover_text("Wait for the current operation to finish.")
                    .clicked()
            })
            .inner
        })
        .inner;
    ui.add_space(3.0);
    closed
}

pub(in crate::docker) fn form_section(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
    Frame::none()
        .fill(theme(ui).bg_card)
        .rounding(12.0)
        .inner_margin(11.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            draw(ui);
        });
}

pub(in crate::docker) fn form_label(ui: &mut Ui, text: &str) {
    ui.colored_label(theme(ui).text_muted, text);
}

pub(in crate::docker) fn form_text(ui: &mut Ui, value: &mut String, hint: &str) -> egui::Response {
    ui.add_sized(
        [ui.available_width(), ui.spacing().interact_size.y],
        text_input(ui, egui::TextEdit::singleline(value).font(egui::TextStyle::Monospace), hint)
            .desired_width(f32::INFINITY),
    )
}

pub(in crate::docker) fn text_input<'a>(
    ui: &Ui,
    edit: egui::TextEdit<'a>,
    hint: impl Into<String>,
) -> egui::TextEdit<'a> {
    edit.hint_text(RichText::new(hint).color(theme(ui).text_muted))
        .margin(egui::Margin::symmetric(9.0, 4.0))
        .vertical_align(egui::Align::Center)
        .min_size(egui::vec2(0.0, ui.spacing().interact_size.y))
}

pub(in crate::docker) fn form_segments<T: Copy + PartialEq>(
    ui: &mut Ui,
    selected: &mut T,
    choices: &[(T, &str)],
) {
    let p = theme(ui);
    Frame::none()
        .fill(p.bg_input)
        .rounding(14.0)
        .inner_margin(3.0)
        .show(ui, |ui| {
            let width = ui.available_width();
            let gap = ui.spacing().item_spacing.x;
            let equal_width =
                (width - gap * choices.len().saturating_sub(1) as f32 - 1.0) / choices.len() as f32;
            ui.set_width(width);
            ui.horizontal_wrapped(|ui| {
                for &(value, label) in choices {
                    let active = *selected == value;
                    let (fill, text) = if active {
                        (p.accent, p.accent_text)
                    } else {
                        (egui::Color32::TRANSPARENT, p.text_muted)
                    };
                    let mut button = egui::Button::new(RichText::new(label).color(text))
                        .fill(fill)
                        .stroke(egui::Stroke::NONE)
                        .rounding(100.0)
                        .selected(active);
                    if equal_width >= 108.0 {
                        button =
                            button.min_size(egui::vec2(equal_width, ui.spacing().interact_size.y));
                    }
                    if ui.add(focus_button(button)).clicked() {
                        *selected = value;
                    }
                }
            });
        });
}

pub(in crate::docker) fn resource_dialog(
    ui: &Ui, id: &'static str, title: &str, engine_name: &str, create: bool,
    error: Option<&str>, disabled_reason: &str, fields: impl FnOnce(&mut Ui) -> bool,
) -> (bool, bool) {
    let window = if create {
        form_dialog(ui.ctx(), id, title, 500.0)
    } else {
        dialog(ui.ctx(), id, title)
    };
    let mut close = false;
    let mut submit = false;
    window.show(ui.ctx(), |ui| {
        if create {
            close = form_header(ui, title, engine_name, true);
        } else {
            dialog_style(ui);
            ui.label(engine_name);
        }
        let ready = fields(ui);
        if let Some(error) = error {
            ui.colored_label(theme(ui).danger, error);
        }
        submit = resource_footer(ui, title, create, ready, &mut close, disabled_reason);
    });
    (close, submit)
}

pub(in crate::docker) fn resource_footer(
    ui: &mut Ui, title: &str, themed: bool, enabled: bool, close: &mut bool, disabled_reason: &str,
) -> bool {
    let layout = if themed {
        egui::Layout::right_to_left(egui::Align::Center)
    } else {
        egui::Layout::left_to_right(egui::Align::Center)
    };
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
        layout,
        |ui| {
            if !themed && ui.button("Cancel").clicked() {
                *close = true;
            }
            let button = if themed { super::primary(ui, title) } else { egui::Button::new(title) };
            let submit = ui.add_enabled(enabled, focus_button(button))
                .on_disabled_hover_text(disabled_reason)
                .clicked();
            if themed && ui.button("Cancel").clicked() {
                *close = true;
            }
            submit
        },
    ).inner
}

pub(in crate::docker) fn resource_fields(ui: &mut Ui, name: &mut String, hint: &str, driver: &str) {
    form_label(ui, "Name");
    ui.add_sized(
        [ui.available_width(), ui.spacing().interact_size.y],
        text_input(
            ui,
            egui::TextEdit::singleline(name).font(egui::TextStyle::Monospace),
            hint,
        )
        .desired_width(f32::INFINITY)
        .char_limit(255),
    );
    form_label(
        ui,
        "Use letters, numbers, underscores, dots, or dashes. Start with a letter or number.",
    );
    ui.horizontal(|ui| {
        form_label(ui, "Driver");
        chip(ui, driver, theme(ui).text_secondary);
    });
}

pub(in crate::docker) fn action_footer(
    ui: &mut Ui, label: &str, destructive: bool, enabled: bool,
    close: &mut bool, cancel: impl Into<egui::WidgetText>, reason: &str,
) -> bool {
    let p = theme(ui);
    ui.add_space(4.0);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 26.0),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let (fill, color) = if destructive {
                (p.danger, egui::Color32::WHITE)
            } else {
                (p.accent, p.accent_text)
            };
            let button = |text: egui::WidgetText, fill| {
                focus_button(egui::Button::new(text).fill(fill)
                    .stroke(egui::Stroke::NONE).rounding(6.0)
                    .min_size(egui::vec2(66.0, 26.0)))
            };
            let title = RichText::new(label).strong().color(color);
            let submit = ui.add_enabled(enabled, button(title.into(), fill))
                .on_disabled_hover_text(reason).clicked();
            *close |= ui.add(button(cancel.into(), p.bg_button)).clicked()
                || ui.input(|input| input.key_pressed(egui::Key::Escape));
            submit
        },
    ).inner
}

pub(in crate::docker) fn action_clicked(
    ui: &mut Ui, enabled: bool, widget: impl egui::Widget, reason: impl Into<egui::WidgetText>,
) -> bool {
    ui.add_enabled(enabled, widget).on_disabled_hover_text(reason).clicked()
}
