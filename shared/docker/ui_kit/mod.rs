//! Docker page styling, dialogs, and the shared list/detail layout.

pub(super) mod requests;

use crate::remote_desktop::ui_kit;
use egui::{Frame, RichText, Ui};

#[derive(Default)]
pub(in crate::docker) struct FilteredIndex<F> {
    query: String,
    filter: Option<F>,
    pub(in crate::docker) rows: Vec<usize>,
}

impl<F: Copy + PartialEq> FilteredIndex<F> {
    pub(in crate::docker) fn invalidate(&mut self) {
        self.filter = None;
    }

    pub(in crate::docker) fn update<'a, T: 'a>(
        &mut self,
        query: &str,
        filter: F,
        rows: impl IntoIterator<Item = &'a T>,
        matches: impl Fn(&T, F, &str) -> bool,
    ) -> bool {
        if self.query == query && self.filter == Some(filter) {
            return false;
        }
        self.query = query.into();
        self.filter = Some(filter);
        let query = query.trim().to_lowercase();
        self.rows.clear();
        self.rows.extend(rows.into_iter().enumerate().filter_map(|(index, row)| {
            matches(row, filter, &query).then_some(index)
        }));
        true
    }
}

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
        (egui::TextStyle::Small, 10.5),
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

pub(in crate::docker) fn panel(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    Frame::none()
        .fill(theme(ui).bg_card)
        .rounding(14.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui);
        });
}

pub(in crate::docker) fn detail_card(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    Frame::none().fill(theme(ui).bg_subtle).rounding(12.0).inner_margin(10.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        contents(ui);
    });
}

pub(in crate::docker) fn detail_fact(
    ui: &mut Ui,
    label: &str,
    extra_line: bool,
    contents: impl FnOnce(&mut Ui),
) {
    let extra_height = if extra_line {
        ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y
    } else {
        0.0
    };
    let height = ui.text_style_height(&egui::TextStyle::Body)
        + ui.spacing().item_spacing.y + ui.spacing().interact_size.y + extra_height;
    detail_card(ui, |ui| {
        ui.set_min_height(height);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        form_label(ui, label);
        contents(ui);
    });
}

pub(in crate::docker) fn removal_notice(ui: &mut Ui, reason: &str) {
    let p = theme(ui);
    Frame::none()
        .fill(p.bg_card.lerp_to_gamma(p.warning, 0.13))
        .rounding(12.0)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                chip(ui, crate::lucide::LOCK, p.warning);
                ui.vertical(|ui| {
                    ui.colored_label(p.warning, RichText::new("Removal is blocked").strong());
                    ui.label(reason);
                });
            });
        });
}

pub(in crate::docker) fn copy_value(ui: &mut Ui, value: &str, hint: &str) {
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 42.0).max(0.0);
        table_label(ui, width, egui::Label::new(RichText::new(value).monospace())).on_hover_text(value);
        if ui.add(focus_button(egui::Button::new(crate::lucide::COPY))).on_hover_text(hint).clicked() {
            ui.ctx().copy_text(value.to_owned());
        }
    });
}

pub(in crate::docker) fn detail_header(
    ui: &mut Ui,
    title: impl FnOnce(&mut Ui),
    actions: impl FnOnce(&mut Ui),
) {
    let width = ui.available_width();
    if width >= 400.0 {
        ui.horizontal_top(|ui| {
            let title_width = width * 0.48;
            column(ui, title_width, 0.0, title);
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                egui::Layout::right_to_left(egui::Align::Min).with_main_wrap(true),
                actions,
            );
        });
    } else {
        title(ui);
        actions(ui);
    }
}

pub(in crate::docker) fn tile(ui: &mut Ui, label: &str, value: &str) {
    let p = theme(ui);
    Frame::none()
        .fill(p.bg_subtle)
        .rounding(8.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(label).small().color(p.text_muted));
            ui.add(egui::Label::new(value).truncate()).on_hover_text(value);
        });
}

pub(in crate::docker) fn column<R>(
    ui: &mut Ui,
    width: f32,
    height: f32,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(width);
            contents(ui)
        },
    ).inner
}

pub(in crate::docker) fn table_label(ui: &mut Ui, width: f32, label: egui::Label) -> egui::Response {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 20.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_width(width);
            ui.add(label.truncate())
        },
    ).inner
}

pub(in crate::docker) fn row_column(ui: &mut Ui, width: f32, height: f32, draw: impl FnOnce(&mut Ui)) {
    column(ui, width, height, |ui| {
        ui.set_min_height(height);
        draw(ui);
    });
}

pub(in crate::docker) fn primary_line(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(ui.spacing().interact_size.y);
        draw(ui);
    });
}

pub(in crate::docker) fn loading_rows(ui: &mut Ui, label: &str) {
    let palette = theme(ui);
    ui.colored_label(palette.text_muted, label);
    let height = ui.spacing().interact_size.y;
    let width = ui.available_width();
    for fraction in [0.70, 0.48, 0.59] {
        let (row, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
        ui.painter().rect_filled(row, 6.0, palette.bg_subtle);
        let placeholder = egui::Rect::from_min_size(
            row.left_center() + egui::vec2(6.0, -2.0),
            egui::vec2((width - 12.0).max(0.0) * fraction, 4.0),
        );
        ui.painter().rect_filled(placeholder, 2.0, palette.bg_button);
    }
}

pub(in crate::docker) fn table_row(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    label: &str,
    index: usize,
    selected: bool,
    enabled: bool,
    content_height: f32,
    draw: impl FnOnce(&mut Ui),
) -> bool {
    let palette = theme(ui);
    ui.push_id(id, |ui| {
        let rect = egui::Rect::from_min_size(
            ui.available_rect_before_wrap().min,
            egui::vec2(ui.available_width(), content_height + 8.0),
        );
        let sense = if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        // Register the row before its children so the menu keeps its own click target.
        let mut response = ui.interact(rect, ui.id().with("select-row"), sense);
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                ui.is_enabled() && enabled,
                selected,
                label,
            )
        });
        response = if enabled {
            response.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            response.on_hover_text("Wait for the engine connection.")
        };
        let fill = if selected {
            palette.bg_card_active
        } else if enabled && response.hovered() {
            palette.bg_card_hover
        } else if index % 2 == 0 {
            palette.bg_subtle
        } else {
            palette.bg_card
        };
        Frame::none()
            .fill(fill)
            .rounding(8.0)
            .inner_margin(egui::Margin { left: 10.0, right: 6.0, top: 4.0, bottom: 4.0 })
            .show(ui, |ui| {
                ui.style_mut().interaction.selectable_labels = false;
                ui.set_min_width(ui.available_width());
                ui.set_min_height(content_height);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), content_height),
                    egui::Layout::left_to_right(egui::Align::Center),
                    draw,
                );
            });
        if selected {
            let marker = egui::Rect::from_center_size(
                rect.left_center() + egui::vec2(1.5, 0.0),
                egui::vec2(3.0, rect.height() * 0.54),
            );
            ui.painter().rect_filled(marker, 2.0, palette.accent);
        }
        if response.has_focus() {
            ui.painter()
                .rect_stroke(rect, 8.0, egui::Stroke::new(1.0_f32, palette.accent));
        }
        enabled && response.clicked()
    })
    .inner
}

pub(in crate::docker) fn row_menu(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.visuals_mut().widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
        ui.menu_button("⋯", contents)
            .response
            .on_hover_text("Row options");
    });
}

pub(in crate::docker) fn status_dot(ui: &mut Ui, text: &str, color: egui::Color32, filled: bool) {
    let dot = if filled { "●" } else { "○" };
    ui.label(
        RichText::new(format!("{dot}  {text}"))
            .small()
            .strong()
            .color(color),
    );
}

pub(in crate::docker) fn cell(ui: &mut Ui, text: &str, width: f32, color: egui::Color32) {
    table_label(ui, width, egui::Label::new(RichText::new(text).color(color)))
        .on_hover_text(text);
}

pub(in crate::docker) fn chip(ui: &mut Ui, text: &str, color: egui::Color32) {
    egui::Frame::none()
        .fill(color.gamma_multiply(0.16))
        .rounding(100.0)
        .inner_margin(egui::Margin::symmetric(6.0, 2.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).small().color(color));
        });
}

pub(in crate::docker) fn table_header(ui: &mut Ui, columns: &[(&str, f32)]) {
    ui.scope(|ui| {
        ui.style_mut().override_text_style = Some(egui::TextStyle::Small);
        let p = theme(ui);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            for &(label, width) in columns {
                let mut title = label.to_ascii_lowercase();
                if let Some(first) = title.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                cell(ui, &title, width, p.text_muted);
            }
        });
    });
    ui.add_space(2.0);
}

pub(in crate::docker) fn code(ui: &mut Ui, contents: &str) {
    let p = theme(ui);
    Frame::none()
        .fill(p.terminal_bg)
        .rounding(8.0)
        .inner_margin(9.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.add(
                egui::Label::new(RichText::new(contents).monospace().color(p.log_stdout))
                    .wrap()
                    .selectable(true),
            );
        });
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(in crate::docker) enum Pane {
    List,
    Detail,
}

pub(in crate::docker) fn resource_panes(
    ui: &mut Ui,
    tabs: Option<egui::Rect>,
    mut show: impl FnMut(&mut Ui, Pane),
) {
    let available = ui.available_size();
    let minimum = if available.x < 790.0 { 560.0 } else { 350.0 };
    if available.y < minimum {
        egui::ScrollArea::vertical()
            .id_salt("docker-compact-workspace")
            .show(ui, |ui| {
                draw_panes(
                    ui,
                    egui::vec2(ui.available_width(), minimum),
                    None,
                    &mut show,
                );
            });
    } else {
        draw_panes(ui, available, tabs, &mut show);
    }
}

fn draw_panes(
    ui: &mut Ui,
    size: egui::Vec2,
    tabs: Option<egui::Rect>,
    show: &mut impl FnMut(&mut Ui, Pane),
) {
    let (area, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let gap = 14.0;
    let (list, detail) = if size.x >= 790.0 {
        let split = area.left() + (size.x - gap) * 0.50;
        let detail_top = tabs
            .filter(|tabs| tabs.right() <= split)
            .map_or(area.top(), |tabs| tabs.top());
        (
            egui::Rect::from_min_max(area.min, egui::pos2(split, area.bottom())),
            egui::Rect::from_min_max(egui::pos2(split + gap, detail_top), area.max),
        )
    } else {
        let split = area.top() + (size.y - gap) * 0.45;
        (
            egui::Rect::from_min_max(area.min, egui::pos2(area.right(), split)),
            egui::Rect::from_min_max(egui::pos2(area.left(), split + gap), area.max),
        )
    };
    for (pane, rect) in [(Pane::List, list), (Pane::Detail, detail)] {
        ui.painter().rect_filled(rect, 14.0, theme(ui).bg_card);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(pane)
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(ui.clip_rect().intersect(rect));
        show(&mut child, pane);
    }
}
