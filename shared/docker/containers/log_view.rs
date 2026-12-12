//! Container log filters and formatted display for the bounded log buffer.

use super::{log_entry, log_model::{Level, Line}};
use crate::docker::{page, ui_kit::chip};
use egui::{RichText, Ui};
use std::sync::Arc;

const RENDER_LIMIT: usize = 500;

#[derive(Default)]
pub(super) struct LogView {
    source: Option<Arc<str>>,
    lines: Vec<Line>,
    counts: [usize; 3],
    visible: page::FilteredIndex<Level>,
    search: String,
    level: Level,
    raw: bool,
    raw_text: Option<String>,
    wrap: bool,
    export_error: Option<String>,
}

impl LogView {
    pub(super) fn clear_capture(&mut self) {
        self.source = None;
        self.lines.clear();
        self.counts = [0; 3];
        self.visible = Default::default();
        self.raw_text = None;
        self.export_error = None;
    }

    fn load_lines(&mut self, source: &Arc<str>) {
        if self
            .source
            .as_ref()
            .is_none_or(|last| !Arc::ptr_eq(last, source))
        {
            self.source = Some(source.clone());
            self.lines = source.lines().map(Line::parse).collect();
            self.visible.invalidate();
            self.counts = [0; 3];
            for entry in &self.lines {
                match entry.level {
                    Some(Level::Info) => self.counts[0] += 1,
                    Some(Level::Warn) => self.counts[1] += 1,
                    Some(Level::Error) => self.counts[2] += 1,
                    _ => {}
                }
            }
        }
    }

    pub(super) fn filters(&mut self, ui: &mut Ui, source: &Arc<str>) {
        self.load_lines(source);
        let p = page::theme(ui);
        let render_levels = |ui: &mut Ui, selected: &mut Level| {
            egui::Frame::none()
                .fill(p.terminal_bg)
                .rounding(100.0)
                .inner_margin(2.0)
                .show(ui, |ui| {
                    let choices = [
                        (Level::All, "All", self.lines.len(), None),
                        (Level::Info, "Info", self.counts[0], Some(p.success)),
                        (Level::Warn, "Warn", self.counts[1], Some(p.warning)),
                        (Level::Error, "Error", self.counts[2], Some(p.danger)),
                    ];
                    let rtl = ui.layout().prefer_right_to_left();
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 1.0;
                        for index in 0..choices.len() {
                            let (level, label, count, color) = choices[if rtl {
                                choices.len() - 1 - index
                            } else {
                                index
                            }];
                            let caption = format!("{label} {count}");
                            if !rtl {
                                if let Some(color) = color {
                                    ui.label(RichText::new("●").small().color(color));
                                }
                            }
                            page::detail_tab(ui, selected, level, &caption);
                            if rtl {
                                if let Some(color) = color {
                                    ui.label(RichText::new("●").small().color(color));
                                }
                            }
                        }
                    });
                });
        };
        let hint = "Filter by text or context";
        if ui.available_width() >= 455.0 {
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    render_levels(ui, &mut self.level);
                    crate::docker::ui_kit::search_field(
                        ui,
                        &mut self.search,
                        hint,
                        ui.available_width(),
                    );
                },
            );
        } else {
            crate::docker::ui_kit::search_field(ui, &mut self.search, hint, ui.available_width());
            render_levels(ui, &mut self.level);
        }
        self.update_filter();
    }

    fn update_filter(&mut self) {
        let changed = self.visible.update(&self.search, self.level, &self.lines, |line, level, search| {
            (level == Level::All || line.level == Some(level))
                && (search.is_empty() || line.raw.to_lowercase().contains(search))
        });
        if changed {
            self.raw_text = None;
        }
    }

    fn raw_text(&mut self) -> &str {
        self.raw_text.get_or_insert_with(|| {
            let mut text = String::new();
            for (position, &index) in self.visible.rows.iter().enumerate() {
                if position != 0 {
                    text.push('\n');
                }
                text.push_str(&self.lines[index].raw);
            }
            text
        })
    }

    pub(super) fn options(&mut self, ui: &mut Ui) {
        let p = page::theme(ui);
        let caption = "Wrap lines";
        let font = egui::TextStyle::Button.resolve(ui.style());
        let label_width = ui
            .painter()
            .layout_no_wrap(caption.into(), font.clone(), p.text_secondary)
            .size()
            .x;
        let track_width = 27.0;
        let size = egui::vec2(
            label_width + track_width + 22.0,
            ui.spacing().interact_size.y,
        );
        let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
        if response.clicked()
            || (response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)))
        {
            self.wrap = !self.wrap;
            response.mark_changed();
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Checkbox,
                ui.is_enabled(),
                self.wrap,
                caption,
            )
        });
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            100.0,
            if response.hovered() {
                p.bg_button_hover
            } else {
                p.bg_button
            },
        );
        if response.has_focus() {
            painter.rect_stroke(rect, 100.0, egui::Stroke::new(1.0_f32, p.text_primary));
        }
        let track = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 8.0 + track_width / 2.0, rect.center().y),
            egui::vec2(track_width, 15.0),
        );
        painter.rect_filled(track, 100.0, if self.wrap { p.accent } else { p.bg_input });
        let knob_x = if self.wrap {
            track.right() - 7.5
        } else {
            track.left() + 7.5
        };
        painter.circle_filled(
            egui::pos2(knob_x, track.center().y),
            5.0,
            if self.wrap {
                p.accent_text
            } else {
                p.text_muted
            },
        );
        painter.text(
            egui::pos2(track.right() + 6.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            caption,
            font,
            p.text_primary,
        );

        egui::Frame::none()
            .fill(p.terminal_bg)
            .rounding(100.0)
            .inner_margin(2.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    page::detail_tab(ui, &mut self.raw, false, "Formatted");
                    page::detail_tab(ui, &mut self.raw, true, "Raw");
                });
            });
    }

    pub(super) fn preview(&mut self, ui: &mut Ui, container: &str, text: &Arc<str>) {
        self.load_lines(text);
        let p = page::theme(ui);
        egui::Frame::none()
            .fill(p.terminal_bg)
            .rounding(11.0)
            .inner_margin(5.0)
            .show(ui, |ui| {
                ui.push_id(("recent-log-entry", container), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let tail = &self.lines[self.lines.len().saturating_sub(3)..];
                    for (index, line) in tail.iter().enumerate() {
                        log_entry::render(ui, index, line, false, self.wrap);
                    }
                });
            });
    }

    pub(super) fn download(&mut self, ui: &mut Ui, text: &str) {
        if ui
            .add_enabled(
                !text.is_empty(),
                page::focus_button(egui::Button::new(crate::lucide::DOWNLOAD)),
            )
            .on_hover_text("Save all captured logs")
            .clicked()
        {
            if let Some(path) = rfd::FileDialog::new()
                .set_file_name("container.log")
                .save_file()
            {
                use std::io::Write;
                self.export_error = std::fs::File::create_new(path)
                    .and_then(|mut file| file.write_all(text.as_bytes()))
                    .err()
                    .map(|error| format!("Could not save logs: {error}"));
            }
        }
    }

    pub(super) fn body(&mut self, ui: &mut Ui, following: bool, auto_scroll: bool) {
        let p = page::theme(ui);
        if let Some(error) = &self.export_error {
            ui.colored_label(p.danger, error);
        }

        if self.raw {
            self.raw_text();
        }
        let visible = &self.visible.rows;
        let displayed = if self.raw {
            visible.len()
        } else {
            visible.len().min(RENDER_LIMIT)
        };
        let height = (ui.available_height() - 45.0).max(24.0);
        egui::Frame::none()
            .fill(p.terminal_bg)
            .rounding(12.0)
            .inner_margin(8.0)
            .show(ui, |ui| {
                let width = ui.available_width();
                ui.set_min_width(width);
                egui::ScrollArea::both()
                    .id_salt("container-log-well")
                    .max_height(height)
                    .auto_shrink([false, false])
                    .stick_to_bottom(auto_scroll)
                    .show(ui, |ui| {
                        ui.set_width(width);
                        ui.spacing_mut().interact_size.y = 19.0;
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.spacing_mut().button_padding.y = 1.0;
                        if visible.is_empty() {
                            ui.colored_label(
                                p.text_muted,
                                if self.lines.is_empty() {
                                    "No log entries yet."
                                } else {
                                    "No logs match these filters."
                                },
                            );
                        } else if self.raw {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(self.raw_text.as_deref().unwrap_or_default())
                                        .monospace()
                                        .color(p.log_stdout),
                                )
                                .wrap_mode(if self.wrap {
                                    egui::TextWrapMode::Wrap
                                } else {
                                    egui::TextWrapMode::Extend
                                })
                                .selectable(true),
                            );
                        } else {
                            let mut date = None;
                            for &index in &visible[visible.len() - displayed..] {
                                let line = &self.lines[index];
                                if line.date != date {
                                    date = line.date;
                                    if let Some(date) = date {
                                        let caption = date.format("%b %-d, %Y").to_string();
                                        let width = ui
                                            .painter()
                                            .layout_no_wrap(
                                                caption.clone(),
                                                egui::TextStyle::Small.resolve(ui.style()),
                                                p.text_muted,
                                            )
                                            .size()
                                            .x
                                            + 12.0;
                                        ui.horizontal(|ui| {
                                            ui.add_space(
                                                ((ui.available_width() - width) / 2.0).max(0.0),
                                            );
                                            chip(ui, &caption, p.text_muted);
                                        });
                                    }
                                }
                                log_entry::render(ui, index, line, true, self.wrap);
                            }
                        }
                    });
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Showing {displayed} of {} captured lines",
                            self.lines.len()
                        ))
                        .small()
                        .color(p.text_muted),
                    );
                    if following {
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                chip(ui, "● Following live", p.success);
                            },
                        );
                    }
                });
            });
    }
}

#[cfg(test)]
#[test]
fn log_filter_tracks_level_query_and_capture_changes() {
    let mut logs = LogView {
        lines: [
            r#"{"level":"warn","msg":"Retrying"}"#,
            r#"{"level":"info","msg":"Retrying"}"#,
            "Unrelated entry",
        ].into_iter().map(Line::parse).collect(),
        ..Default::default()
    };
    logs.search = " RETRY ".into();
    logs.update_filter();
    assert_eq!(logs.visible.rows, [0, 1]);
    assert_eq!(logs.raw_text().lines().count(), 2);
    logs.level = Level::Warn;
    logs.update_filter();
    assert_eq!(logs.visible.rows, [0]);
    assert_eq!(logs.raw_text(), r#"{"level":"warn","msg":"Retrying"}"#);
    logs.clear_capture();
    logs.update_filter();
    assert!(logs.visible.rows.is_empty());
    assert_eq!(logs.raw_text(), "");
}

#[test]
fn parsed_preview_lines_follow_the_source_snapshot() {
    let mut view = LogView::default();
    let source: Arc<str> = "first\nsecond".into();
    view.load_lines(&source);
    let first = view.lines.as_ptr();
    view.load_lines(&source);
    assert_eq!(view.lines.as_ptr(), first);
    view.load_lines(&"latest".into());
    assert_eq!(view.lines.len(), 1);
    assert_eq!(view.lines[0].message, "latest");
}
