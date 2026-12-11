//! Draws the selected container's statistics and tracks the visible subscription.

use super::stats_backend::{start_stream, Pending, Sample};
use crate::docker::{Engine, FormattedValue};
use egui::{RichText, Ui};
use std::{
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

#[derive(Default)]
pub struct Stats {
    pending: Option<Pending>,
    latest: Option<Sample>,
    error: Option<String>,
    retry_at: Option<Instant>,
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
        if self.latest.is_some() || self.error.is_some() {
            self.pause();
        } else if crate::docker::valid_container_id(id) {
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
        self.sample(ui, engine, id, stale, true);
        self.metrics(ui);
    }

    fn sample(&mut self, ui: &mut Ui, engine: &Engine, id: &str, stale: bool, live: bool) {
        if stale {
            self.pause();
        } else {
            if let Some(pending) = &self.pending {
                if let Some(sample) = pending.latest.lock().unwrap().take() {
                    self.latest = Some(sample);
                    self.error = None;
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
            if !live && (self.latest.is_some() || self.error.is_some()) {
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
            let message = if self.latest.is_some() {
                "Showing last sample · reconnecting…"
            } else {
                "Waiting for Docker stats · reconnecting…"
            };
            ui.colored_label(p.warning, message).on_hover_text(error);
        } else if self.latest.is_none() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Waiting for the first Docker sample…");
            });
        }
    }

    fn metrics(&self, ui: &mut Ui) {
        let p = crate::docker::page::theme(ui);
        let values = self
            .latest
            .as_ref()
            .map(|sample| {
                [
                    display(&sample.cpu),
                    display(&sample.memory),
                    display(&sample.network),
                    display(&sample.block),
                ]
            })
            .unwrap_or(["Unavailable"; 4]);
        let sample = self.latest.as_ref();
        let cpu = sample.and_then(|sample| sample.cpu.value).map(|percent| (percent / 100.0) as f32);
        let memory = sample.and_then(|sample| sample.memory.value).and_then(|[used, limit]| {
            (limit > 0).then(|| used as f32 / limit as f32)
        });
        let width = ui.available_width();
        let columns = if width >= 365.0 {
            4
        } else if width >= 240.0 {
            2
        } else {
            1
        };
        let metrics = [
            ("CPU", values[0], cpu),
            ("Memory", values[1], memory),
            ("Network I/O", values[2], None),
            ("Block I/O", values[3], None),
        ];
        for row in metrics.chunks(columns) {
            ui.columns(row.len(), |columns| {
                for (column, &(label, value, usage)) in columns.iter_mut().zip(row) {
                    egui::Frame::none()
                        .fill(p.bg_subtle)
                        .rounding(8.0)
                        .inner_margin(7.0)
                        .show(column, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(RichText::new(label).small().color(p.text_muted));
                            ui.add(egui::Label::new(RichText::new(value).strong()).truncate())
                                .on_hover_text(value);
                            let (track, _) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 3.0), egui::Sense::hover(),
                            );
                            if let Some(usage) = usage {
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
            latest: Some(Sample {
                cpu: crate::docker::parse_formatted_percent("1%"),
                memory: empty.clone(),
                network: empty.clone(),
                block: empty,
            }),
            error: None,
            retry_at: Some(Instant::now()),
        };
        stats.pause();
        assert!(cancel.load(Ordering::Acquire));
        assert!(stats.retry_at.is_none());
        assert_eq!(stats.latest.unwrap().cpu.value, Some(1.0));
    }
}
