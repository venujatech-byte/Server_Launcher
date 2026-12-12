//! Draws the selected container's statistics and tracks the visible subscription.

use super::{
    stats_backend::{self, start_stream, Pending, Sample},
    stats_charts,
};
use crate::docker::{ui_kit::requests::Read, Engine, FormattedValue};
use egui::{RichText, Ui};
use std::{
    collections::VecDeque,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};

const RETRY_DELAY: Duration = Duration::from_secs(5);

mod overview;

pub struct Stats {
    pending: Option<Pending>,
    overview: Option<Read<Sample>>,
    error: Option<String>,
    retry_at: Option<Instant>,
    history: VecDeque<(Instant, Sample)>,
    window: u64,
    paused: bool,
}

impl Default for Stats {
    fn default() -> Self {
        Self {
            pending: None,
            overview: None,
            error: None,
            retry_at: None,
            history: VecDeque::new(),
            window: 60,
            paused: false,
        }
    }
}

impl Stats {
    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub(super) fn pause(&mut self) {
        self.overview = None;
        self.pending = None;
        self.retry_at = None;
    }

    pub fn render(&mut self, ui: &mut Ui, engine: &Engine, id: &str, running: bool, stale: bool) {
        self.overview = None;
        if !crate::docker::valid_container_id(id) || !running {
            self.close();
            ui.label("Stats are available for running containers.");
            return;
        }
        let p = crate::docker::page::theme(ui);
        let status = |ui: &mut Ui, stats: &Self| {
            let (label, color) = if stats.paused {
                ("Paused", p.text_muted)
            } else if stale || stats.error.is_some() {
                ("Reconnecting", p.warning)
            } else if stats.pending.is_some() && !stats.history.is_empty() {
                ("● Live", p.success)
            } else {
                ("Connecting", p.text_muted)
            };
            crate::docker::ui_kit::chip(ui, label, color);
            if label == "● Live" {
                let mut recent = stats.history.iter().rev();
                if let Some(((latest, _), (previous, _))) = recent.next().zip(recent.next()) {
                    let interval = latest.duration_since(*previous).as_secs_f32();
                    ui.colored_label(p.text_muted, format!("Sample interval {interval:.1} s"))
                        .on_hover_text("Time between the two most recent samples");
                }
            }
        };
        let controls = |ui: &mut Ui, stats: &mut Self| {
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let label = if stats.paused {
                        format!("{}  Resume", crate::lucide::PLAY)
                    } else {
                        format!("{}  Pause", crate::lucide::PAUSE)
                    };
                    if ui
                        .add(crate::docker::page::focus_button(
                            egui::Button::new(label).rounding(100.0),
                        ))
                        .clicked()
                    {
                        stats.paused = !stats.paused;
                        if stats.paused {
                            stats.pause();
                        }
                        ui.ctx().request_repaint();
                    }
                    egui::Frame::none()
                        .fill(p.bg_input)
                        .rounding(100.0)
                        .inner_margin(2.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 1.0;
                                for (seconds, label) in
                                    [(900, "15 min"), (300, "5 min"), (60, "1 min")]
                                {
                                    let active = stats.window == seconds;
                                    let (fill, color) = if active {
                                        (p.bg_button, p.text_primary)
                                    } else {
                                        (egui::Color32::TRANSPARENT, p.text_muted)
                                    };
                                    let button =
                                        egui::Button::new(RichText::new(label).color(color))
                                            .fill(fill)
                                            .stroke(egui::Stroke::NONE)
                                            .rounding(100.0)
                                            .selected(active);
                                    if ui.add(crate::docker::page::focus_button(button)).clicked() {
                                        stats.window = seconds;
                                    }
                                }
                            });
                        });
                },
            );
        };
        if ui.available_width() >= 455.0 {
            ui.horizontal(|ui| {
                status(ui, self);
                controls(ui, self);
            });
        } else {
            ui.horizontal(|ui| status(ui, self));
            controls(ui, self);
        }
        if !self.paused {
            self.sample(ui, engine, id, stale);
        }
        stats_charts::render(
            ui,
            &self.history,
            Duration::from_secs(self.window),
            self.paused,
        );
    }

    fn sample(&mut self, ui: &mut Ui, engine: &Engine, id: &str, stale: bool) {
        if stale {
            self.pause();
        } else {
            if let Some(pending) = &self.pending {
                if let Some((at, sample)) = pending.latest.lock().unwrap().take() {
                    self.history.push_back((at, sample));
                    while self.history.len() > 1024
                        || self.history.front().is_some_and(|(first, _)| {
                            at.duration_since(*first) > Duration::from_secs(900)
                        })
                    {
                        self.history.pop_front();
                    }
                    self.error = None;
                    ui.ctx().request_repaint();
                }
                let error = match pending.done.try_recv() {
                    Ok(error) => Some(error),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => {
                        Some("The Docker stats worker disconnected.".into())
                    }
                };
                if let Some(error) = error {
                    self.pending = None;
                    self.error = Some(error);
                    self.retry_at = Some(Instant::now() + RETRY_DELAY);
                }
            }
            if self.pending.is_none() {
                let wait = self.retry_at.map_or(Duration::ZERO, |deadline| {
                    deadline.saturating_duration_since(Instant::now())
                });
                if wait.is_zero() {
                    let ctx = ui.ctx().clone();
                    match start_stream(engine, id, move || ctx.request_repaint()) {
                        Ok(pending) => self.pending = Some(pending),
                        Err(error) => {
                            self.error = Some(format!("Could not start Docker stats: {error}"));
                            self.retry_at = Some(Instant::now() + RETRY_DELAY);
                            ui.ctx().request_repaint_after(RETRY_DELAY);
                        }
                    }
                } else {
                    ui.ctx().request_repaint_after(wait);
                }
            }
        }

        let p = crate::docker::page::theme(ui);
        if stale {
            ui.colored_label(p.warning, "Waiting for the Docker connection.");
        } else if let Some(error) = &self.error {
            let message = if !self.history.is_empty() {
                "Showing last sample · reconnecting…"
            } else {
                "Waiting for Docker stats · reconnecting…"
            };
            ui.colored_label(p.warning, message).on_hover_text(error);
        } else if self.history.is_empty() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Waiting for the first Docker sample…");
            });
        }
    }
}

#[cfg(test)]
mod tests;
