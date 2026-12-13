//! Captures and parses selected container statistics on a cancellable worker.

use crate::docker::{
    parsers::parse_bytes_value, parse_formatted_percent, DockerCommand, Engine, FormattedValue,
};
use serde_json::Value;
use std::{
    io::{self, BufRead, BufReader, Read},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

const SAMPLE_DEADLINE: Duration = Duration::from_secs(20);

pub(super) struct Sample {
    pub(super) cpu: FormattedValue<f64>,
    pub(super) memory: FormattedValue<[u64; 2]>,
    pub(super) network: FormattedValue<[u64; 2]>,
    pub(super) block: FormattedValue<[u64; 2]>,
}

fn bytes_pair(raw: &str) -> FormattedValue<[u64; 2]> {
    let value = raw.split_once('/').and_then(|(left, right)| {
        Some([parse_bytes_value(left)?, parse_bytes_value(right)?])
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

pub(super) fn snapshot(engine: Engine, id: &str, cancel: &AtomicBool) -> Result<Sample, String> {
    let output = engine.read_with_cancel(
        "stats", &["--no-stream", "--format", "json", "--", id], Some(cancel),
    )?;
    read_sample(&mut output.as_bytes())
        .map_err(|err| err.to_string())?
        .ok_or_else(|| "Docker did not return a stats sample.".into())
}

pub(super) struct Pending {
    pub(super) latest: Arc<Mutex<Option<(Instant, Sample)>>>,
    pub(super) done: Receiver<String>,
    pub(super) cancel: Arc<AtomicBool>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

pub(super) fn start_stream(
    engine: &Engine,
    id: &str,
    wake: impl Fn() + Send + 'static,
) -> io::Result<Pending> {
    let mut command = engine
        .command(DockerCommand::new(engine.target(), "stats").args(["--format", "json", "--", id]));
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);

    let (done, receive) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let latest = Arc::new(Mutex::new(None));
    let worker_cancel = Arc::clone(&cancel);
    let worker_latest = Arc::clone(&latest);
    std::thread::Builder::new()
        .name("docker-stats".into())
        .spawn(move || {
            let error = match command.spawn().and_then(|mut child| {
                let (samples, reader) = crate::docker::engine::start_reader(&mut child, 1, |stdout, send| {
                    std::thread::Builder::new().name("docker-stats-reader".into()).spawn(move || {
                        let mut reader = BufReader::new(stdout);
                        while let Ok(Some(sample)) = read_sample(&mut reader) {
                            if send.send(sample).is_err() {
                                break;
                            }
                        }
                    })
                })?;
                Ok((child, samples, reader))
            }) {
                Ok((mut child, samples, reader)) => {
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
                                *worker_latest.lock().unwrap() = Some((last_sample, sample));
                                wake();
                            }
                            Err(RecvTimeoutError::Timeout) => {}
                            Err(RecvTimeoutError::Disconnected) => {
                                break "The Docker stats stream ended."
                            }
                        }
                    };
                    drop(samples);
                    crate::docker::stop_stream(&mut child);
                    let _ = reader.join();
                    error.to_owned()
                }
                Err(error) => format!("Could not start Docker stats: {error}"),
            };
            let _ = done.send(error);
            wake();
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

    #[cfg(unix)]
    #[test]
    fn missing_stats_pipe_stops_the_process() {
        use std::os::unix::process::CommandExt;
        let mut child = std::process::Command::new("sleep").arg("30")
            .stdout(Stdio::null()).process_group(0).spawn().unwrap();
        let result = crate::docker::engine::start_reader::<Sample>(&mut child, 1, |_, _| unreachable!());
        assert!(result.is_err());
        assert!(child.try_wait().unwrap().is_some());
    }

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
    fn stats_keep_the_display_values_when_units_parse() {
        let sample = Sample::from_json(&serde_json::json!({
            "CPUPerc": "0.03%",
            "MemUsage": "2MiB / 1GiB",
            "NetIO": "539kB / 606kB",
            "BlockIO": "unavailable"
        }));
        assert_eq!(sample.cpu.value, Some(0.03));
        assert_eq!(sample.memory.value, Some([2_097_152, 1_073_741_824]));
        assert_eq!(sample.network.value, Some([539_000, 606_000]));
        assert_eq!(sample.network.raw, "539kB / 606kB");
        assert_eq!(sample.block.value, None);
    }
}
