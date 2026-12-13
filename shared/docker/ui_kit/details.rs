//! Resource cards, detail values, and split pane layout.

use super::{chip, column, focus_button, form_label, table_label, theme};
use egui::{Frame, RichText, Ui};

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

impl crate::docker::jobs::JobSnapshot {
    pub(in crate::docker) fn show_operation(&self, ui: &mut Ui, resource: &str, unknown: &'static str, failure: &str) {
        ui.label(format!("{resource} {} · {}", self.operation, self.state.label(unknown)));
        if self.state == crate::docker::jobs::JobState::Failed {
            let text = self.output.trim();
            ui.colored_label(theme(ui).danger, if text.is_empty() { failure } else { text });
        }
    }
}
