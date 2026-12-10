//! Sample resource use only while the selected container Stats view is active.

use crate::docker::{
    parse_formatted_bytes, parse_formatted_percent, DockerCommand, Engine, FormattedValue,
};
use egui::{RichText, Ui};
use serde_json::Value;
use std::{
    io::{self, BufRead, BufReader, Read},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, TryRecvError},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

const RETRY_DELAY: Duration = Duration::from_secs(5);
const SAMPLE_DEADLINE: Duration = Duration::from_secs(20);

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
    latest: Arc<Mutex<Option<Sample>>>,
    done: Receiver<String>,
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

    pub(super) fn cached(&self, ui: &mut Ui) -> bool {
        if self.latest.is_none() {
            return false;
        }
        ui.label("Last sample");
        self.metrics(ui);
        true
    }

    pub fn render(&mut self, ui: &mut Ui, engine: &Engine, id: &str, running: bool, stale: bool) {
        if !crate::docker::valid_container_id(id) || !running {
            self.close();
            ui.label("Stats are available for running containers.");
            return;
        }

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
            if self.pending.is_none() {
                let wait = self.retry_at.map_or(Duration::ZERO, |deadline| {
                    deadline.saturating_duration_since(Instant::now())
                });
                if wait.is_zero() {
                    match start_stream(ui, engine, id) {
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

        self.metrics(ui);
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
        let width = ui.available_width();
        let columns = if width >= 520.0 {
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
                            ui.add(egui::Label::new(RichText::new(value).strong()).truncate())
                                .on_hover_text(value);
                        });
                }
            });
        }
    }
}

fn start_stream(ui: &Ui, engine: &Engine, id: &str) -> io::Result<Pending> {
    let mut command = engine
        .command(DockerCommand::new(engine.target(), "stats").args(["--format", "json", "--", id]));
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);

    let (done, receive) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let latest = Arc::new(Mutex::new(None));
    let worker_cancel = Arc::clone(&cancel);
    let worker_latest = Arc::clone(&latest);
    let ctx = ui.ctx().clone();
    std::thread::Builder::new()
        .name("docker-stats".into())
        .spawn(move || {
            let error = match command.spawn() {
                Ok(mut child) => {
                    let stdout = child.stdout.take().expect("stdout is piped");
                    let (send, samples) = mpsc::sync_channel(1);
                    let reader = std::thread::Builder::new()
                        .name("docker-stats-reader".into())
                        .spawn(move || {
                            let mut reader = BufReader::new(stdout);
                            while let Ok(Some(sample)) = read_sample(&mut reader) {
                                if send.send(sample).is_err() {
                                    break;
                                }
                            }
                        });
                    let mut last_sample = Instant::now();
                    let error = loop {
                        if worker_cancel.load(Ordering::Acquire) {
                            break "Docker stats paused.";
                        }
                        if last_sample.elapsed() >= SAMPLE_DEADLINE {
                            break "Docker stats did not return a sample within 20 seconds.";
                        }
                        match samples.recv_timeout(Duration::from_millis(250)) {
                            Ok(sample) => {
                                last_sample = Instant::now();
                                *worker_latest.lock().unwrap() = Some(sample);
                                ctx.request_repaint();
                            }
                            Err(RecvTimeoutError::Timeout) => {}
                            Err(RecvTimeoutError::Disconnected) => {
                                break "The Docker stats stream ended."
                            }
                        }
                    };
                    drop(samples);
                    crate::docker::stop_stream(&mut child);
                    if let Ok(reader) = reader {
                        let _ = reader.join();
                    }
                    error.to_owned()
                }
                Err(error) => format!("Could not start Docker stats: {error}"),
            };
            let _ = done.send(error);
            ctx.request_repaint();
        })?;
    Ok(Pending {
        latest,
        done: receive,
        cancel,
    })
}

fn read_sample(reader: &mut impl BufRead) -> io::Result<Option<Sample>> {
    let mut line = Vec::new();
    loop {
        line.clear();
        if (&mut *reader).take(8 * 1024).read_until(b'\n', &mut line)? == 0 {
            return Ok(None);
        }
        if line.last() != Some(&b'\n') {
            reader.skip_until(b'\n')?;
            continue;
        }
        // Docker CLI can prefix streamed rows with terminal cursor and clear sequences.
        if let Some(start) = line.iter().position(|&byte| byte == b'{') {
            let json = &line[start..];
            if let Some(end) = json.iter().rposition(|&byte| byte == b'}') {
                if let Ok(value) = serde_json::from_slice::<Value>(&json[..=end]) {
                    if value["CPUPerc"].is_string() {
                        return Ok(Some(Sample::from_json(&value)));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_reads_multiple_samples_after_terminal_controls_and_bad_rows() {
        let input = format!(
            "}} {{ bad\n{}\n\x1b[H\x1b[J{{\"CPUPerc\":\"1%\"}}\n{{\"CPUPerc\":\"2%\"}}\n",
            "a".repeat(9 * 1024)
        );
        let mut reader = input.as_bytes();
        assert_eq!(
            read_sample(&mut reader).unwrap().unwrap().cpu.value,
            Some(1.0)
        );
        assert_eq!(
            read_sample(&mut reader).unwrap().unwrap().cpu.value,
            Some(2.0)
        );
        assert!(read_sample(&mut reader).unwrap().is_none());
    }

    #[test]
    fn pausing_cancels_the_worker_and_keeps_the_last_sample() {
        let (_sent, done) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut stats = Stats {
            pending: Some(Pending {
                latest: Arc::new(Mutex::new(None)),
                done,
                cancel: Arc::clone(&cancel),
            }),
            latest: Some(Sample::from_json(&serde_json::json!({"CPUPerc": "1%"}))),
            error: None,
            retry_at: Some(Instant::now()),
        };
        stats.pause();
        assert!(cancel.load(Ordering::Acquire));
        assert!(stats.retry_at.is_none());
        assert_eq!(stats.latest.unwrap().cpu.value, Some(1.0));
    }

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
