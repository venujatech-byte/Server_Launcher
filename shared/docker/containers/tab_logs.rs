//! Draws recent container or Compose logs and the follow controls.

use super::log_view::LogView;
use super::logs_backend::{container_logs, Session};
use crate::docker::Engine;
use egui::{RichText, Ui};
use std::sync::atomic::Ordering;

#[derive(Default)]
pub struct Logs {
    session: Option<Session>,
    auto_scroll: bool,
    view: LogView,
}

impl Logs {
    pub fn close(&mut self) {
        if self.session.take().is_some() {
            self.view.clear_capture();
        }
    }

    pub fn render(&mut self, ui: &mut Ui, engine: &Engine, id: &str, stale: bool) {
        if !crate::docker::valid_container_id(id) {
            self.close();
            ui.label("Select a container to view its logs.");
            return;
        }
        let engine = engine.clone();
        let id = id.to_owned();
        self.render_session(ui, stale, true, move |follow| {
            Ok(container_logs(&engine, &id, "200", follow))
        });
    }

    pub(in crate::docker) fn preview(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        id: &str,
        stale: bool,
    ) {
        if stale || !crate::docker::valid_container_id(id) {
            self.close();
            ui.label("Recent logs are unavailable.");
            return;
        }
        let session = self.session.get_or_insert_with(|| {
            let engine = engine.clone();
            let id = id.to_owned();
            Session::start(
                repaint(ui),
                move |_| Ok(container_logs(&engine, &id, "3", false)),
                false,
            )
        });
        let (text, error, done) = {
            let mut output = session.output.lock().unwrap();
            (output.text(), output.error.clone(), output.done)
        };
        if let Some(error) = error {
            ui.colored_label(crate::docker::page::theme(ui).warning, error);
        } else if text.is_empty() {
            ui.label(if done {
                "No logs were returned."
            } else {
                "Loading recent logs…"
            });
        } else {
            preview_entries(ui, id, &text);
        }
    }

    pub(in crate::docker) fn render_with(
        &mut self,
        ui: &mut Ui,
        stale: bool,
        make_command: impl Fn(bool) -> Result<std::process::Command, String> + Send + Clone + 'static,
    ) {
        self.render_session(ui, stale, false, make_command);
    }

    fn render_session(
        &mut self,
        ui: &mut Ui,
        stale: bool,
        container: bool,
        make_command: impl Fn(bool) -> Result<std::process::Command, String> + Send + Clone + 'static,
    ) {
        const STALE_MESSAGE: &str = "Waiting for the engine connection before reading logs.";
        if stale {
            ui.colored_label(crate::docker::page::theme(ui).warning, STALE_MESSAGE);
            if let Some(session) = &self.session {
                session.cancel.store(true, Ordering::Release);
            } else {
                return;
            }
        }
        if self.session.is_none() {
            self.session = Some(Session::start(repaint(ui), make_command.clone(), false));
            self.auto_scroll = true;
        }
        let session = self.session.as_ref().unwrap();
        let (text, error, done, clipped) = {
            let mut output = session.output.lock().unwrap();
            (
                output.text(),
                output.error.clone(),
                output.done,
                output.clipped,
            )
        };
        let following = session.follow && !done && !session.cancel.load(Ordering::Acquire);
        let mut restart = None;
        if container {
            self.view.filters(ui, &text);
        }
        let p = crate::docker::page::theme(ui);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let reload = if container {
                format!("{}  Reload", crate::lucide::REFRESH_CW)
            } else {
                "Reload recent".into()
            };
            if ui
                .add_enabled(
                    !stale,
                    crate::docker::page::focus_button(egui::Button::new(reload)),
                )
                .on_disabled_hover_text(STALE_MESSAGE)
                .clicked()
            {
                restart = Some(false);
            }
            if ui
                .add_enabled(
                    !stale,
                    crate::docker::page::focus_button(egui::Button::new(
                        if following && container {
                            RichText::new("●  Stop following").color(p.success)
                        } else if following {
                            RichText::new("Stop following")
                        } else {
                            RichText::new("Follow")
                        },
                    )),
                )
                .on_disabled_hover_text(STALE_MESSAGE)
                .clicked()
            {
                if following {
                    session.cancel.store(true, Ordering::Release);
                } else {
                    restart = Some(true);
                }
            }
            if container {
                self.view.options(ui);
            } else {
                ui.checkbox(&mut self.auto_scroll, "Auto-scroll");
            }
            if ui
                .add_enabled(
                    !text.is_empty(),
                    crate::docker::page::focus_button(egui::Button::new(if container {
                        format!("{}  Copy", crate::lucide::COPY)
                    } else {
                        "Copy logs".into()
                    })),
                )
                .on_hover_text("Copy all captured logs")
                .clicked()
            {
                ui.ctx().copy_text(text.to_string());
            }
            if container {
                self.view.download(ui, &text);
            }
        });
        if let Some(follow) = restart {
            self.session = Some(Session::start(repaint(ui), make_command, follow));
        }
        if let Some(error) = error {
            ui.colored_label(crate::docker::page::theme(ui).danger, error);
        } else if text.is_empty() && !stale {
            ui.label(if done {
                "No logs were returned."
            } else {
                "Waiting for logs…"
            });
        }
        if clipped {
            ui.label(
                RichText::new("Showing the latest 128 KiB.")
                    .color(crate::docker::page::theme(ui).text_muted),
            );
        }
        if container {
            self.view.body(ui, following, self.auto_scroll);
        } else {
            egui::ScrollArea::vertical()
                .id_salt("container-logs")
                .max_height(ui.available_height())
                .stick_to_bottom(self.auto_scroll)
                .show(ui, |ui| {
                    crate::docker::page::code(ui, &text);
                });
        }
    }
}

fn repaint(ui: &Ui) -> impl Fn() + Clone + Send + 'static {
    let ctx = ui.ctx().clone();
    move || ctx.request_repaint()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docker::containers::logs_backend::Output;
    use std::sync::{atomic::AtomicBool, Arc, Mutex};

    #[test]
    fn stale_logs_stop_following_and_keep_the_captured_output() {
        let output = Arc::new(Mutex::new(Output::default()));
        output.lock().unwrap().append(b"last log line\n");
        let cancel = Arc::new(AtomicBool::new(false));
        let mut logs = Logs {
            session: Some(Session {
                output: Arc::clone(&output),
                cancel: Arc::clone(&cancel),
                follow: true,
            }),
            ..Logs::default()
        };
        let mut empty = Logs::default();
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                logs.render_with(ui, true, |_| unreachable!("stale logs cannot start"));
                empty.render_with(ui, true, |_| unreachable!("stale logs cannot start"));
            });
        });
        assert!(cancel.load(Ordering::Acquire));
        assert_eq!(output.lock().unwrap().text().as_ref(), "last log line\n");
        assert!(logs.session.is_some());
        assert!(empty.session.is_none());
    }
}

fn preview_entries(ui: &mut Ui, container: &str, text: &str) {
    let p = crate::docker::page::theme(ui);
    egui::Frame::none()
        .fill(p.terminal_bg)
        .rounding(12.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            for (index, line) in text
                .lines()
                .rev()
                .take(3)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .enumerate()
            {
                let (timestamp, message) = line
                    .split_once(' ')
                    .filter(|(prefix, _)| chrono::DateTime::parse_from_rfc3339(prefix).is_ok())
                    .unwrap_or(("", line));
                let entry = serde_json::from_str::<serde_json::Value>(message).ok();
                let level = entry.as_ref().and_then(|entry| entry["level"].as_str());
                let summary = entry
                    .as_ref()
                    .and_then(|entry| entry["msg"].as_str().or_else(|| entry["message"].as_str()))
                    .unwrap_or(message);
                let id = ui.make_persistent_id(("recent-log-entry", container, index));
                let mut clicked = false;
                let mut header = egui::collapsing_header::CollapsingState::load_with_default_open(
                    ui.ctx(),
                    id,
                    false,
                )
                .show_header(ui, |ui| {
                    if let Some(time) = timestamp.get(11..19) {
                        ui.label(RichText::new(time).monospace().color(p.text_muted));
                    }
                    if let Some((label, color)) = match level {
                        Some("error" | "ERROR" | "fatal" | "FATAL") => Some(("ERROR", p.danger)),
                        Some("warn" | "WARN" | "warning" | "WARNING") => Some(("WARN", p.warning)),
                        Some("info" | "INFO") => Some(("INFO", p.success)),
                        _ => None,
                    } {
                        crate::docker::containers::chip(ui, label, color);
                    }
                    clicked = ui
                        .add(
                            egui::Label::new(
                                RichText::new(summary).monospace().color(p.log_stdout),
                            )
                            .truncate()
                            .sense(egui::Sense::click()),
                        )
                        .on_hover_text("Open log entry")
                        .clicked();
                });
                if clicked {
                    header.toggle();
                }
                header.body(|ui| {
                    ui.add(
                        egui::Label::new(RichText::new(line).monospace())
                            .wrap()
                            .selectable(true),
                    );
                });
            }
        });
}
