//! Read and display the one-shot resource summary in Container Overview.

use super::*;

fn display<T>(field: &FormattedValue<T>) -> &str {
    if field.value.is_some() {
        &field.raw
    } else {
        "Unavailable"
    }
}

impl Stats {
    pub(in crate::docker::containers) fn snapshot(&mut self, ui: &mut Ui, engine: &Engine, id: &str, stale: bool) {
        self.pending = None;
        self.retry_at = None;
        if stale || self.paused || !crate::docker::valid_container_id(id) {
            self.overview = None;
        } else if let Some(result) = Read::poll(&mut self.overview) {
            match result {
                Ok(sample) => self.history.push_back((Instant::now(), sample)),
                Err(error) => self.error = Some(error),
            }
        } else if self.overview.is_none() && self.history.is_empty() && self.error.is_none() {
            let id = id.to_owned();
            self.overview = Some(Read::start(ui, engine, move |engine, cancel| {
                stats_backend::snapshot(engine, &id, cancel)
            }));
        }
        self.metrics(ui);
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
