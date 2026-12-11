//! Container log filters and formatted display for the bounded log buffer.

use crate::docker::{page, ui_kit::chip};
use egui::{RichText, Ui};
use std::sync::Arc;

const RENDER_LIMIT: usize = 500;

#[derive(Clone, Copy, Default, PartialEq)]
enum Level {
    #[default]
    All,
    Info,
    Warn,
    Error,
}

#[derive(Default)]
pub(super) struct LogView {
    source: Option<Arc<str>>,
    lines: Vec<Line>,
    counts: [usize; 3],
    search: String,
    level: Level,
    raw: bool,
    wrap: bool,
    export_error: Option<String>,
}

struct Line {
    raw: String,
    date: Option<chrono::NaiveDate>,
    time: Option<String>,
    level: Option<Level>,
    context: String,
    message: String,
}

impl Line {
    fn parse(raw: &str) -> Self {
        let (at, body) = raw
            .split_once(' ')
            .and_then(|(stamp, body)| {
                Some((chrono::DateTime::parse_from_rfc3339(stamp).ok()?, body))
            })
            .map_or((None, raw), |(at, body)| {
                (Some(at.with_timezone(&chrono::Utc)), body)
            });
        let entry = serde_json::from_str::<serde_json::Value>(body).ok();
        let field = |name: &str| entry.as_ref().and_then(|entry| entry[name].as_str());
        let level = field("level").and_then(|level| match level.to_ascii_lowercase().as_str() {
            "info" => Some(Level::Info),
            "warn" | "warning" => Some(Level::Warn),
            "error" | "fatal" | "critical" => Some(Level::Error),
            _ => None,
        });
        Self {
            raw: raw.into(),
            date: at.map(|at| at.date_naive()),
            time: at.map(|at| at.format("%H:%M:%S%.3f").to_string()),
            level,
            context: field("context").unwrap_or_default().into(),
            message: field("msg")
                .or_else(|| field("message"))
                .unwrap_or(body)
                .into(),
        }
    }
}

impl LogView {
    pub(super) fn clear_capture(&mut self) {
        self.source = None;
        self.lines.clear();
        self.counts = [0; 3];
        self.export_error = None;
    }

    pub(super) fn filters(&mut self, ui: &mut Ui, source: &Arc<str>) {
        if self
            .source
            .as_ref()
            .is_none_or(|last| !Arc::ptr_eq(last, source))
        {
            self.source = Some(source.clone());
            self.lines = source.lines().map(Line::parse).collect();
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
        ui.horizontal_wrapped(|ui| {
            page::search(ui, &mut self.search, "Filter by text or context");
            for (level, label, count) in [
                (Level::All, "All", self.lines.len()),
                (Level::Info, "Info", self.counts[0]),
                (Level::Warn, "Warn", self.counts[1]),
                (Level::Error, "Error", self.counts[2]),
            ] {
                page::detail_tab(ui, &mut self.level, level, &format!("{label} {count}"));
            }
        });
    }

    pub(super) fn options(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.wrap, "Wrap lines");
        page::detail_tab(ui, &mut self.raw, false, "Formatted");
        page::detail_tab(ui, &mut self.raw, true, "Raw");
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

    pub(super) fn body(&self, ui: &mut Ui, following: bool, auto_scroll: bool) {
        let p = page::theme(ui);
        if let Some(error) = &self.export_error {
            ui.colored_label(p.danger, error);
        }

        let search = self.search.trim().to_lowercase();
        let visible = self
            .lines
            .iter()
            .enumerate()
            .filter(|(_, line)| {
                (self.level == Level::All || line.level == Some(self.level))
                    && (search.is_empty() || line.raw.to_lowercase().contains(&search))
            })
            .collect::<Vec<_>>();
        let displayed = if self.raw {
            visible.len()
        } else {
            visible.len().min(RENDER_LIMIT)
        };
        let height = (ui.available_height() - 33.0).max(48.0);
        egui::Frame::none()
            .fill(p.terminal_bg)
            .rounding(12.0)
            .inner_margin(8.0)
            .show(ui, |ui| {
                let width = ui.available_width();
                ui.set_min_width(width);
                egui::ScrollArea::both()
                    .id_salt("container-log-well")
                    .max_height((height - 16.0).max(32.0))
                    .auto_shrink([false, false])
                    .stick_to_bottom(auto_scroll)
                    .show(ui, |ui| {
                        ui.set_width(width);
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
                            let filtered = visible
                                .iter()
                                .map(|(_, line)| line.raw.as_str())
                                .collect::<Vec<_>>()
                                .join("\n");
                            ui.add(
                                egui::Label::new(
                                    RichText::new(filtered).monospace().color(p.log_stdout),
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
                            for &(index, line) in visible.iter().skip(visible.len() - displayed) {
                                if line.date != date {
                                    date = line.date;
                                    if let Some(date) = date {
                                        ui.vertical_centered(|ui| {
                                            chip(
                                                ui,
                                                &date.format("%b %-d, %Y").to_string(),
                                                p.text_muted,
                                            )
                                        });
                                    }
                                }
                                self.entry(ui, index, line);
                            }
                        }
                    });
            });
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                p.text_muted,
                format!("Showing {displayed} of {} captured lines", self.lines.len()),
            );
            if following {
                chip(ui, "● Following live", p.success);
            }
        });
    }

    fn entry(&self, ui: &mut Ui, index: usize, line: &Line) {
        let p = page::theme(ui);
        let fill = if line.level == Some(Level::Error) {
            p.bg_card.lerp_to_gamma(p.danger, 0.10)
        } else {
            p.terminal_bg
        };
        egui::Frame::none()
            .fill(fill)
            .rounding(8.0)
            .inner_margin(5.0)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    if let Some(time) = &line.time {
                        ui.label(RichText::new(time).small().monospace().color(p.text_muted));
                    }
                    if let Some((label, color)) = match line.level {
                        Some(Level::Info) => Some(("INFO", p.success)),
                        Some(Level::Warn) => Some(("WARN", p.warning)),
                        Some(Level::Error) => Some(("ERROR", p.danger)),
                        _ => None,
                    } {
                        chip(ui, label, color);
                    }
                    let id = ui.make_persistent_id(("formatted-log", index, line.time.as_deref()));
                    egui::collapsing_header::CollapsingState::load_with_default_open(
                        ui.ctx(),
                        id,
                        false,
                    )
                    .show_header(ui, |ui| {
                        ui.vertical(|ui| {
                            if !line.context.is_empty() {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&line.context)
                                            .small()
                                            .monospace()
                                            .color(p.text_muted),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&line.context);
                            }
                            ui.add(
                                egui::Label::new(RichText::new(&line.message).color(p.log_stdout))
                                    .wrap_mode(if self.wrap {
                                        egui::TextWrapMode::Wrap
                                    } else {
                                        egui::TextWrapMode::Truncate
                                    }),
                            );
                        });
                    })
                    .body(|ui| {
                        ui.add(
                            egui::Label::new(RichText::new(&line.raw).monospace())
                                .wrap()
                                .selectable(true),
                        );
                    });
                });
            });
    }
}

#[cfg(test)]
#[test]
fn formatted_logs_keep_plain_messages_and_parse_structured_severity() {
    let line = Line::parse(
        r#"2026-12-07T12:26:04.712Z {"level":"ERROR","context":"Database","msg":"failed"}"#,
    );
    assert_eq!(line.time.as_deref(), Some("12:26:04.712"));
    assert!(line.level == Some(Level::Error));
    assert_eq!(line.context, "Database");
    assert_eq!(line.message, "failed");
    assert_eq!(
        Line::parse("plain log message").message,
        "plain log message"
    );
}
