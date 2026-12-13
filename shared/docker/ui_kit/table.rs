//! Filtered row indexes, table layout, and resource status indicators.

use super::theme;
use egui::{Frame, RichText, Ui};

#[derive(Clone, Copy, Default, PartialEq)]
pub(in crate::docker) enum UsageFilter {
    #[default]
    All,
    InUse,
    Unused,
}

impl UsageFilter {
    pub(in crate::docker) fn show(&mut self, ui: &mut Ui, query: &mut String, hint: &str) {
        ui.horizontal_wrapped(|ui| {
            super::search(ui, query, hint);
            super::filter(ui, self, Self::All, "All");
            super::filter(ui, self, Self::InUse, "In use");
            super::filter(ui, self, Self::Unused, "Unused");
        });
    }

    pub(in crate::docker) fn matches(self, used: Option<bool>) -> bool {
        matches!((self, used), (Self::All, _) | (Self::InUse, Some(true)) | (Self::Unused, Some(false)))
    }
}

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

    /// Keep the displayed position separate from the source index after filtering or sorting.
    pub(in crate::docker) fn show_rows(
        &self, ui: &mut Ui, id: &str, content_height: f32, mut draw: impl FnMut(&mut Ui, usize, usize),
    ) {
        egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(ui.available_height())
            .show_rows(ui, content_height + 8.0, self.rows.len(), |ui, range| {
                for position in range {
                    draw(ui, position, self.rows[position]);
                }
            });
    }

    pub(in crate::docker) fn update<T>(
        &mut self,
        query: &str,
        filter: F,
        rows: impl IntoIterator<Item = T>,
        mut matches: impl FnMut(T, F, &str) -> bool,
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

pub(in crate::docker) fn truncated(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(egui::Label::new(text).truncate())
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

pub(in crate::docker) fn inventory_status(ui: &mut Ui, error: Option<&str>, loading: bool, label: &str) {
    if let Some(error) = error {
        ui.colored_label(theme(ui).danger, error);
    }
    if !loading {
        return;
    }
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

pub(in crate::docker) fn name_cell(ui: &mut Ui, name: &str, width: f32) {
    let label = RichText::new(name).strong().color(theme(ui).text_primary);
    table_label(ui, width, egui::Label::new(label)).on_hover_text(name);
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

/// The name takes the space left by visible columns and their leading gaps.
pub(in crate::docker) fn name_width(width: f32, spacing: f32, others: &[f32]) -> f32 {
    let reserved = others.iter().copied().filter(|w| *w > 0.0).map(|w| w + spacing).sum::<f32>();
    (width - reserved).max(0.0)
}

pub(in crate::docker) fn table_header<const N: usize>(ui: &mut Ui, labels: [&str; N], widths: [f32; N]) {
    ui.scope(|ui| {
        ui.style_mut().override_text_style = Some(egui::TextStyle::Small);
        let p = theme(ui);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            for (label, width) in labels.into_iter().zip(widths) {
                if !label.is_empty() {
                    cell(ui, label, width, p.text_muted);
                }
            }
        });
    });
    ui.add_space(2.0);
}

impl crate::docker::jobs::JobState {
    pub(in crate::docker) fn color(self, p: &crate::theme::ThemePalette) -> egui::Color32 {
        match self {
            Self::Queued | Self::Canceled => p.text_muted,
            Self::Running => p.info,
            Self::Succeeded => p.success,
            Self::Failed => p.danger,
            Self::Unknown => p.warning,
        }
    }
}
