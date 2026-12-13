//! Docker theme, navigation controls, and shared UI exports.

mod details;
mod forms;
pub(super) mod requests;
mod table;

pub(super) use details::*;
pub(super) use forms::*;
pub(super) use table::*;
use egui::{RichText, Ui};

pub fn set_theme(ctx: &egui::Context, palette: &crate::theme::ThemePalette) {
    let mut vivid = palette.clone();
    if vivid.bg_main == crate::theme::ThemeMode::default().palette().bg_main {
        // Vivid SVG surfaces for the default theme. Preserve the user's accent.
        let rgb = egui::Color32::from_rgb;
        vivid.bg_card = rgb(21, 25, 39);
        vivid.bg_subtle = rgb(28, 33, 49);
        vivid.bg_input = rgb(11, 14, 23);
        vivid.bg_button = rgb(38, 44, 61);
        vivid.terminal_bg = vivid.bg_input;
        vivid.bg_card_active = vivid.bg_card.lerp_to_gamma(vivid.accent, 0.24);
        vivid.text_muted = rgb(143, 152, 179);
        vivid.success = rgb(46, 225, 154);
    }
    ctx.data_mut(|data| {
        data.insert_temp(egui::Id::new("docker-theme"), vivid);
        data.insert_temp(egui::Id::new("docker-dialog-theme"), palette.clone());
    });
}

pub(in crate::docker) fn theme(ui: &Ui) -> crate::theme::ThemePalette {
    theme_for(ui.ctx())
}

pub(in crate::docker) fn theme_for(ctx: &egui::Context) -> crate::theme::ThemePalette {
    ctx.data(|data| data.get_temp(egui::Id::new("docker-theme")))
        .unwrap_or_else(|| crate::theme::ThemeMode::default().palette())
}

pub(in crate::docker) fn focus_button(button: egui::Button<'_>) -> impl egui::Widget + '_ {
    move |ui: &mut Ui| {
        let response = ui.add(button);
        if response.enabled() && response.has_focus() {
            ui.painter().rect_stroke(
                response.rect.expand(1.0),
                6.0,
                egui::Stroke::new(1.5_f32, theme(ui).text_primary),
            );
        }
        response
    }
}

pub(in crate::docker) fn primary<'a>(ui: &Ui, label: &'a str) -> egui::Button<'a> {
    let p = theme(ui);
    egui::Button::new(RichText::new(label).strong().color(p.accent_text))
        .fill(p.accent)
        .stroke(egui::Stroke::NONE)
        .rounding(100.0)
}

pub(in crate::docker) fn match_widgets(ui: &mut Ui) {
    let p = theme(ui);
    let style = ui.style_mut();
    for (text_style, size) in [
        (egui::TextStyle::Heading, 16.0),
        (egui::TextStyle::Body, 12.0),
        (egui::TextStyle::Button, 11.5),
        (egui::TextStyle::Small, 11.0),
        (egui::TextStyle::Monospace, 11.0),
    ] {
        if let Some(font) = style.text_styles.get_mut(&text_style) {
            font.size = size;
        }
    }
    style.spacing.item_spacing = egui::vec2(6.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 4.0);
    style.spacing.interact_size.y = 26.0;
    style.spacing.icon_width = 12.0;
    style.spacing.icon_width_inner = 7.0;
    style.visuals.extreme_bg_color = p.bg_input;
    style.visuals.selection.bg_fill = p.accent;
    style.visuals.selection.stroke = egui::Stroke::new(1.0_f32, p.accent_text);
    let widgets = &mut style.visuals.widgets;
    widgets.noninteractive.weak_bg_fill = p.bg_button;
    widgets.noninteractive.bg_stroke =
        egui::Stroke::new(1.0_f32, p.bg_card.lerp_to_gamma(p.text_muted, 0.18));
    widgets.inactive.bg_fill = p.bg_button;
    widgets.inactive.weak_bg_fill = p.bg_button;
    widgets.inactive.rounding = egui::Rounding::same(13.0);
    widgets.hovered.rounding = widgets.inactive.rounding;
    widgets.active.rounding = widgets.inactive.rounding;
    widgets.hovered.bg_fill = p.bg_button_hover;
    widgets.hovered.weak_bg_fill = p.bg_button_hover;
    widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, p.accent);
}

pub(in crate::docker) fn filter<T: PartialEq>(ui: &mut Ui, value: &mut T, option: T, label: &str) {
    let p = theme(ui);
    let active = *value == option;
    let (fill, color) = if active {
        (p.accent, p.accent_text)
    } else {
        (p.bg_button, p.text_secondary)
    };
    if ui
        .add(
            focus_button(egui::Button::new(RichText::new(label).color(color))
                .fill(fill)
                .stroke(egui::Stroke::NONE)
                .rounding(100.0)
                .selected(active)),
        )
        .clicked()
    {
        *value = option;
    }
}

pub(in crate::docker) fn detail_tab<T: PartialEq>(ui: &mut Ui, value: &mut T, option: T, label: &str) {
    let p = theme(ui);
    let selected = *value == option;
    let (fill, color) = if selected {
        (p.info_subtle, p.info)
    } else {
        (egui::Color32::TRANSPARENT, p.text_secondary)
    };
    if ui.add(focus_button(
        egui::Button::new(RichText::new(label).color(color))
            .fill(fill)
            .stroke(egui::Stroke::NONE)
            .rounding(100.0)
            .selected(selected),
    )).clicked() {
        *value = option;
    }
}

pub(in crate::docker) fn search(ui: &mut Ui, query: &mut String, hint: &str) {
    let width = (ui.available_width() * 0.55).clamp(110.0, 345.0);
    search_field(ui, query, hint, width.min(ui.available_width()));
}

pub(in crate::docker) fn search_field(ui: &mut Ui, query: &mut String, hint: &str, width: f32) {
    ui.add_sized(
        egui::vec2(width.max(0.0), ui.spacing().interact_size.y),
        text_input(ui, egui::TextEdit::singleline(query), format!("{}  {hint}", crate::lucide::SEARCH))
            .desired_width(f32::INFINITY),
    );
}

pub(in crate::docker) fn action_dialog(
    ui: &Ui, id: &'static str, title: &str, max_width: f32, icon: &str, destructive: bool,
    body: impl FnOnce(&mut Ui, &crate::theme::ThemePalette),
) {
    let ctx = ui.ctx();
    let p = theme(ui);
    let width = form_width(ctx, max_width);
    dialog(ctx, id, title)
        .title_bar(false)
        .default_width(width)
        .default_height(0.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .frame(egui::Frame::window(&ctx.style()).fill(p.bg_card).rounding(12.0).inner_margin(12.0))
        .show(ctx, |ui| {
            match_widgets(ui);
            ui.set_width(width);
            ui.horizontal(|ui| {
                ui.colored_label(if destructive { p.danger } else { p.info }, icon);
                ui.label(RichText::new(title).heading().strong());
            });
            body(ui, &p);
        });
}
