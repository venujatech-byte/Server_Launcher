//! Capture bounded Buildx output, redact it, and calculate live progress.

use super::*;
use zeroize::Zeroizing;

pub(super) fn run_progress(
    mut command: Command,
    input: Option<Stdio>,
    structured_stdout: bool,
    progress: &Arc<Mutex<Progress>>,
    job: &Job,
    timeout: Duration,
) -> io::Result<Output> {
    let capture = tempfile::NamedTempFile::new()?;
    let mut progress_reader = capture.reopen()?;
    let result = tempfile::tempfile()?;
    if let Some(input) = input {
        command.stdin(input);
    }
    command.stdout(Stdio::from(if structured_stdout {
            result.try_clone()?
        } else {
            capture.as_file().try_clone()?
        }))
        .stderr(Stdio::from(capture.as_file().try_clone()?));
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = job.spawn_engine(&mut command)?;
    drop(command);
    let start = Instant::now();
    let mut seen = 0;
    let mut capture_state = Capture::default();
    let status = loop {
        let length = capture
            .as_file()
            .metadata()
            .map(|info| info.len())
            .unwrap_or(seen);
        if length > CAPTURE_LIMIT
            || result
                .metadata()
                .is_ok_and(|info| info.len() > PREVIEW_LIMIT)
        {
            super::super::stop_stream(&mut child);
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        if length != seen {
            capture_state.read(&mut progress_reader, length - seen, progress, false)
                .inspect_err(|_| super::super::stop_stream(&mut child))?;
            job.wake();
            seen = length;
        }
        let canceled = job.cancel_requested();
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if !canceled && start.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(250));
            }
            result => {
                super::super::stop_stream(&mut child);
                return Err(result
                    .err()
                    .unwrap_or_else(|| {
                        (if canceled { io::ErrorKind::Interrupted }
                        else { io::ErrorKind::TimedOut }).into()
                    }));
            }
        }
    };
    let final_length = capture.as_file().metadata()?.len();
    if final_length > CAPTURE_LIMIT || result.metadata()?.len() > PREVIEW_LIMIT {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    if !capture_state.pending.is_empty() || final_length != seen {
        capture_state.read(&mut progress_reader, final_length - seen, progress, true)?;
        job.wake();
    }
    let mut result = result;
    result.rewind()?;
    let mut stdout = Vec::new();
    result.take(PREVIEW_LIMIT).read_to_end(&mut stdout)?;
    Ok(Output {
        status,
        stdout,
        stderr: Vec::new(),
    })
}

#[derive(Default)]
pub(super) struct Capture {
    pending: Zeroizing<Vec<u8>>,
    tail: super::super::jobs::Tail,
    steps: std::collections::HashMap<String, bool>,
    oversized: bool,
    hidden: bool,
}

impl Capture {
    // Decode complete Buildx records before trimming the displayed log. A key
    // header and its body can arrive in different polls or encoded records.
    pub(super) fn read(
        &mut self,
        reader: &mut impl Read,
        mut remaining: u64,
        progress: &Arc<Mutex<Progress>>,
        finished: bool,
    ) -> io::Result<()> {
        let show = progress.lock().unwrap().show_job_output;
        let tail = &mut self.tail;
        loop {
            let count = remaining.min(LOG_LIMIT) as usize;
            let start = self.pending.len();
            self.pending.resize(start + count, 0);
            reader.read_exact(&mut self.pending[start..])?;
            remaining -= count as u64;
            let end = if finished && remaining == 0 {
                self.pending.len()
            } else {
                self.pending.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1)
            };
            let mut offset = 0;
            if self.oversized || (end == 0 && self.pending.len() >= LOG_LIMIT as usize) {
                // An oversized JSON record may contain an encoded key header.
                if !self.oversized && self.pending.trim_ascii_start().starts_with(b"{") {
                    self.hidden = true;
                    tail.append(b"Build output hidden after oversized JSON record.\n");
                }
                offset = self.pending.iter().position(|&b| b == b'\n').map_or(self.pending.len(), |i| i + 1);
                if show && !self.hidden {
                    tail.append(&self.pending[..offset]);
                }
                self.oversized = end == 0;
            }
            if end > offset {
                let raw = String::from_utf8_lossy(&self.pending[offset..end]);
                let text = Zeroizing::new(parse_progress(&raw, show && !self.hidden, &mut self.steps));
                tail.append(text.as_bytes());
            }
            self.pending.drain(..end.max(offset));
            if remaining == 0 {
                break;
            }
        }
        let log = show.then(|| super::super::jobs::redact(tail.complete(finished), &[]));
        update_progress(progress, log, self.counts());
        Ok(())
    }

    pub(super) fn counts(&self) -> Option<(usize, usize)> {
        (!self.steps.is_empty()).then(|| {
            (self.steps.values().filter(|&&complete| complete).count(), self.steps.len())
        })
    }
}

fn update_progress(progress: &Arc<Mutex<Progress>>, log: Option<String>, counts: Option<(usize, usize)>) {
    let summary = if let Some((complete, total)) = counts {
        Some(format!("{complete} of {total} reported build steps completed"))
    } else {
        log.as_deref()
            .and_then(|log| log.lines().rfind(|line| !line.trim().is_empty() && *line != "[redacted]"))
            .map(|line| line.chars().take(240).collect())
    };

    let mut progress = progress.lock().unwrap();
    progress.job_output = log.map(Into::into);
    if let Some(summary) = summary.filter(|summary| progress.summary.as_ref() != Some(summary)) {
        progress.mirror(&summary);
        progress.summary = Some(summary);
    }
}

fn parse_progress(raw: &str, show_output: bool, steps: &mut std::collections::HashMap<String, bool>) -> String {
    use base64::Engine as _;
    let mut out = String::new();
    for line in raw.lines() {
        if let Ok(value) = serde_json::from_str::<Value>(line) {
            let mut handled = false;
            if let Some(vertices) = value["vertexes"].as_array() {
                handled = true;
                for vertex in vertices {
                    let cached = vertex["cached"].as_bool() == Some(true);
                    let finished = !vertex["completed"].is_null();
                    if let Some(id) = vertex["digest"].as_str().filter(|id| id.len() <= 128) {
                        if steps.len() >= 4096 && !steps.contains_key(id) {
                            steps.clear();
                        }
                        steps.entry(id.to_owned())
                            .and_modify(|complete| *complete |= cached || finished)
                            .or_insert(cached || finished);
                    }
                    if !show_output {
                        continue;
                    }
                    if let Some(name) = vertex["name"].as_str() {
                        let error = vertex["error"].as_str().filter(|value| !value.is_empty());
                        let status = if error.is_some() {
                            "Failed"
                        } else if cached {
                            "Cached"
                        } else if finished {
                            "Done"
                        } else if vertex["started"].is_null() {
                            "Pending"
                        } else {
                            "Running"
                        };
                        let timing = vertex["started"]
                            .as_str()
                            .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                            .map(|started| {
                                let completed = vertex["completed"]
                                    .as_str()
                                    .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok());
                                if let Some(completed) = completed {
                                    let millis = (completed - started).num_milliseconds().max(0);
                                    format!("\tElapsed {:.1}s", millis as f64 / 1000.0)
                                } else if status == "Running" {
                                    format!("\tStarted {}", started.to_rfc3339())
                                } else {
                                    String::new()
                                }
                            })
                            .unwrap_or_default();
                        append_text(&mut out, &format!("{status} · {name}{timing}"));
                        if let Some(error) = error {
                            append_text(&mut out, error);
                        }
                    }
                }
            }
            if let Some(logs) = value["logs"].as_array().filter(|_| show_output) {
                handled = true;
                for log in logs {
                    if let Some(encoded) = log.get("data").and_then(Value::as_str) {
                        if let Ok(decoded) =
                            base64::engine::general_purpose::STANDARD.decode(encoded)
                        {
                            append_text(&mut out, &String::from_utf8_lossy(&decoded));
                        }
                    }
                }
            }
            if handled || value["statuses"].is_array() {
                continue;
            }
        }
        if show_output {
            append_text(&mut out, line);
        }
    }
    out
}

fn append_text(out: &mut String, value: &str) {
    out.extend(
        value
            .chars()
            .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t')),
    );
    if !out.ends_with('\n') {
        out.push('\n');
    }
}

// Only classify explicit npm errors in the redacted log. A quiet install can still be running.
pub(super) fn npm_network_hint(log: &str) -> &'static str {
    for line in log.lines().rev() {
        let mut words = line.split_whitespace().skip_while(|word| *word != "npm").skip(1);
        if !matches!(words.next(), Some("error" | "ERR!")) || words.next() != Some("code") {
            continue;
        }
        return match words.next() {
            Some("EAI_AGAIN" | "ENOTFOUND") => "npm could not resolve a hostname. Check DNS and the registry address inside the Docker builder on the selected machine.",
            Some("ETIMEDOUT" | "ESOCKETTIMEDOUT") => "An npm network request timed out. Check registry access and proxy settings inside the Docker builder on the selected machine.",
            _ => "",
        };
    }
    ""
}

#[test]
fn npm_network_errors_require_an_explicit_code() {
    assert!(npm_network_hint("#8 12.4 npm ERR! code EAI_AGAIN").contains("DNS"));
    assert!(npm_network_hint("npm error code ENOTFOUND").contains("DNS"));
    assert!(npm_network_hint("npm error code ETIMEDOUT").contains("proxy"));
    for log in ["Running · RUN npm ci", "Timeout, server not responding.", "[redacted]",
        "npm error code EAI_AGAIN\nnpm error code ERESOLVE"] {
        assert!(npm_network_hint(log).is_empty());
    }
}
