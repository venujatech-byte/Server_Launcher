//! Draws the selected container's statistics and tracks the visible subscription.

use super::{
    stats_backend::{start_stream, Pending, Sample},
    stats_charts,
};
use crate::docker::{Engine, FormattedValue};
use egui::{RichText, Ui};
use std::{
    collections::VecDeque,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};

const RETRY_DELAY: Duration = Duration::from_secs(5);

fn display<T>(field: &FormattedValue<T>) -> &str {
    if field.value.is_some() {
        &field.raw
    } else {
        "Unavailable"
    }
}

pub struct Stats {
    pending: Option<Pending>,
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
        self.pending = None;
        self.retry_at = None;
    }

    pub(super) fn snapshot(&mut self, ui: &mut Ui, engine: &Engine, id: &str, stale: bool) {
        if !self.history.is_empty() || self.error.is_some() {
            self.pause();
        } else if !self.paused && crate::docker::valid_container_id(id) {
            self.sample(ui, engine, id, stale, false);
        }
        self.metrics(ui);
    }

    pub fn render(&mut self, ui: &mut Ui, engine: &Engine, id: &str, running: bool, stale: bool) {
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
            self.sample(ui, engine, id, stale, true);
        }
        stats_charts::render(
            ui,
            &self.history,
            Duration::from_secs(self.window),
            self.paused,
        );
    }

    fn sample(&mut self, ui: &mut Ui, engine: &Engine, id: &str, stale: bool, live: bool) {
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
            if !live && (!self.history.is_empty() || self.error.is_some()) {
                self.pause();
                return;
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

        if !live {
            return;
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

    fn metrics(&self, ui: &mut Ui) {
        let p = crate::docker::page::theme(ui);
        let sample = self.history.back().map(|(_, sample)| sample);
        let cpu = sample.and_then(|sample| sample.cpu.value);
        let memory = sample
            .and_then(|sample| sample.memory.value)
            .and_then(|[used, limit]| (limit > 0).then(|| used as f32 / limit as f32));
        let width = ui.available_width();
        let columns = if width >= 365.0 {
            4
        } else if width >= 240.0 {
            2
        } else {
            1
        };
        let (used, limit) = sample
            .and_then(|sample| stats_charts::reported_pair(&sample.memory))
            .unwrap_or(("Unavailable", ""));
        let (down, up) = sample
            .and_then(|sample| stats_charts::reported_pair(&sample.network))
            .map_or(("Unavailable".into(), String::new()), |(down, up)| {
                (format!("↓ {down}"), format!("↑ {up} sent"))
            });
        let (read, write) = sample
            .and_then(|sample| stats_charts::reported_pair(&sample.block))
            .map_or(("Unavailable".into(), String::new()), |(read, write)| {
                (format!("{read} read"), format!("{write} written"))
            });
        let memory_note = memory.map_or_else(String::new, |fraction| {
            format!("of {limit}, {:.1}%", fraction * 100.0)
        });
        let metrics = [
            (
                "CPU",
                sample
                    .map_or("Unavailable", |sample| display(&sample.cpu))
                    .to_owned(),
                if cpu == Some(0.0) {
                    "Idle".into()
                } else {
                    String::new()
                },
                cpu.map(|percent| percent as f32 / 100.0),
            ),
            ("Memory", used.to_owned(), memory_note, memory),
            ("Network I/O", down, up, None),
            ("Block I/O", read, write, None),
        ];
        for row in metrics.chunks(columns) {
            ui.columns(row.len(), |columns| {
                for (column, (label, value, note, usage)) in columns.iter_mut().zip(row) {
                    egui::Frame::none()
                        .fill(p.bg_subtle)
                        .rounding(8.0)
                        .inner_margin(7.0)
                        .show(column, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(RichText::new(*label).small().color(p.text_muted));
                            ui.add(egui::Label::new(RichText::new(value).strong()).truncate())
                                .on_hover_text(value);
                            ui.add(
                                egui::Label::new(RichText::new(note).small().color(p.text_muted))
                                    .truncate(),
                            )
                            .on_hover_text(note);
                            let (track, _) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 3.0),
                                egui::Sense::hover(),
                            );
                            if let Some(usage) = *usage {
                                ui.painter().rect_filled(track, 2.0, p.bg_button);
                                let mut fill = track;
                                fill.set_width(track.width() * usage.clamp(0.0, 1.0));
                                ui.painter().rect_filled(fill, 2.0, p.accent);
                            }
                        });
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    };

    #[test]
    fn pausing_cancels_the_worker_and_keeps_the_last_sample() {
        let (_sent, done) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let empty = FormattedValue {
            raw: String::new(),
            value: None,
        };
        let mut stats = Stats {
            pending: Some(Pending {
                latest: Arc::new(Mutex::new(None)),
                done,
                cancel: Arc::clone(&cancel),
            }),
            history: VecDeque::from([(
                Instant::now(),
                Sample {
                    cpu: crate::docker::parse_formatted_percent("1%"),
                    memory: empty.clone(),
                    network: empty.clone(),
                    block: empty,
                },
            )]),
            error: None,
            retry_at: Some(Instant::now()),
            ..Stats::default()
        };
        stats.pause();
        assert!(cancel.load(Ordering::Acquire));
        assert!(stats.retry_at.is_none());
        assert_eq!(stats.history.back().unwrap().1.cpu.value, Some(1.0));
    }
}
