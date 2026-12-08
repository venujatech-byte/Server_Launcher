use super::{
    parse_formatted_bytes, parse_formatted_percent, parse_json_lines, DockerCommand, Engine,
    FormattedValue,
};
use egui::{RichText, Ui};
use serde_json::Value;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_secs(2);

struct Sample {
    cpu: FormattedValue<f64>,
    memory: FormattedValue<[u64; 2]>,
    network: FormattedValue<[u64; 2]>,
    block: FormattedValue<[u64; 2]>,
}

fn bytes_pair(raw: &str) -> FormattedValue<[u64; 2]> {
    let value = raw.split_once('/').and_then(|(left, right)| {
        Some([
            parse_formatted_bytes(left).value?,
            parse_formatted_bytes(right).value?,
        ])
    });
    FormattedValue {
        raw: raw.into(),
        value,
    }
}

impl Sample {
    fn from_json(value: &Value) -> Self {
        let field = |name: &str| value[name].as_str().unwrap_or_default();
        Self {
            cpu: parse_formatted_percent(field("CPUPerc")),
            memory: bytes_pair(field("MemUsage")),
            network: bytes_pair(field("NetIO")),
            block: bytes_pair(field("BlockIO")),
        }
    }
}

fn display<T>(field: &FormattedValue<T>) -> &str {
    if field.value.is_some() {
        &field.raw
    } else {
        "Unavailable"
    }
}

struct Pending {
    receive: Receiver<Result<Sample, String>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

#[derive(Default)]
pub struct Stats {
    pending: Option<Pending>,
    latest: Option<Sample>,
    error: Option<String>,
    requested: Option<Instant>,
}

impl Stats {
    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn render(&mut self, ui: &mut Ui, engine: &Engine, id: &str, running: bool, stale: bool) {
        if !super::valid_container_id(id) || !running {
            self.close();
            ui.label("Stats are available for running containers.");
            return;
        }

        if stale {
            self.pending = None;
            self.requested = None;
            ui.colored_label(
                super::page::theme(ui).warning,
                "Stats are stale. Waiting for the engine connection.",
            );
        } else {
            if let Some(pending) = &self.pending {
                let completed = match pending.receive.try_recv() {
                    Ok(result) => Some(result),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => {
                        Some(Err("The Docker stats request disconnected.".into()))
                    }
                };
                if let Some(result) = completed {
                    self.pending = None;
                    match result {
                        Ok(sample) => {
                            self.latest = Some(sample);
                            self.error = None;
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
            }

            if self.pending.is_none() {
                let wait = self.requested.map_or(Duration::ZERO, |then| {
                    INTERVAL.saturating_sub(then.elapsed())
                });
                if wait.is_zero() {
                    self.requested = Some(Instant::now());
                    match sample(ui, engine, id) {
                        Ok(pending) => self.pending = Some(pending),
                        Err(error) => {
                            self.error = Some(error.to_string());
                            ui.ctx().request_repaint_after(INTERVAL);
                        }
                    }
                } else {
                    ui.ctx().request_repaint_after(wait);
                }
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(
                super::page::theme(ui).warning,
                if self.latest.is_some() {
                    format!("Stats are stale. {error}")
                } else {
                    error.clone()
                },
            );
        } else if self.latest.is_none() && !stale {
            ui.spinner();
        }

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
        let p = super::page::theme(ui);
        let width = ui.available_width();
        let columns = if width >= 435.0 {
            4
        } else if width >= 240.0 {
            2
        } else {
            1
        };
        let metrics = [
            ("CPU", values[0]),
            ("Memory", values[1]),
            ("Network I/O", values[2]),
            ("Block I/O", values[3]),
        ];
        for row in metrics.chunks(columns) {
            ui.columns(row.len(), |columns| {
                for (column, &(label, value)) in columns.iter_mut().zip(row) {
                    egui::Frame::none()
                        .fill(p.bg_subtle)
                        .rounding(8.0)
                        .inner_margin(7.0)
                        .show(column, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(RichText::new(label).small().color(p.text_muted));
                            ui.add(egui::Label::new(RichText::new(value).strong()).wrap());
                        });
                }
            });
        }
    }
}

fn sample(ui: &Ui, engine: &Engine, id: &str) -> std::io::Result<Pending> {
    let command = engine.command(DockerCommand::new(engine.target(), "stats").args([
        "--no-stream",
        "--format",
        "json",
        "--",
        id,
    ]));
    let (send, receive) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let ctx = ui.ctx().clone();
    std::thread::Builder::new()
        .name("docker-stats".into())
        .spawn(move || {
            let result = crate::remote::docker_process_output(
                command,
                Duration::from_secs(10),
                Some(&worker_cancel),
                None,
            )
            .map_err(|error| format!("Could not sample Docker stats: {error}"))
            .and_then(|output| {
                if !output.status.success() {
                    return Err("Docker could not sample stats on this engine.".into());
                }
                let text = String::from_utf8_lossy(&output.stdout);
                parse_json_lines(&text)?
                    .first()
                    .map(Sample::from_json)
                    .ok_or_else(|| "Docker returned no sample.".into())
            });
            let _ = send.send(result);
            ctx.request_repaint();
        })?;
    Ok(Pending { receive, cancel })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_keep_the_display_values_when_units_parse() {
        let sample = Sample::from_json(&serde_json::json!({
            "CPUPerc": "0.03%",
            "MemUsage": "2MiB / 1GiB",
            "NetIO": "539kB / 606kB",
            "BlockIO": "unavailable"
        }));
        assert_eq!(sample.cpu.value, Some(0.03));
        assert_eq!(sample.memory.value, Some([2_097_152, 1_073_741_824]));
        assert_eq!(display(&sample.network), "539kB / 606kB");
        assert_eq!(display(&sample.block), "Unavailable");
    }
}
