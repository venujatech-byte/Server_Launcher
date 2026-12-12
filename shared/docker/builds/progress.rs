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
    let mut pending = false;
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
            pending = capture_progress(&mut progress_reader, length, progress, false)
                .inspect_err(|_| super::super::stop_stream(&mut child))?;
            job.wake();
            seen = length;
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if !job.cancel_requested() && start.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(250));
            }
            result => {
                super::super::stop_stream(&mut child);
                return Err(result
                    .err()
                    .unwrap_or_else(|| io::ErrorKind::TimedOut.into()));
            }
        }
    };
    let final_length = capture.as_file().metadata()?.len();
    if final_length > CAPTURE_LIMIT || result.metadata()?.len() > PREVIEW_LIMIT {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    if pending || final_length != seen {
        capture_progress(&mut progress_reader, final_length, progress, true)?;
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

/// Return whether an unterminated record needs a final read at process exit.
pub(super) fn capture_progress(
    reader: &mut (impl Read + Seek),
    length: u64,
    progress: &Arc<Mutex<Progress>>,
    finished: bool,
) -> io::Result<bool> {
    // Include the preceding byte so a cut cannot strip a credential's label.
    let count = length.min(LOG_LIMIT + 1);
    reader.seek(SeekFrom::Start(length - count))?;
    let mut bytes = Zeroizing::new(vec![0; count as usize]);
    reader.read_exact(&mut bytes)?;
    let start = if length > LOG_LIMIT {
        bytes.iter().position(|&b| b == b'\n').map_or(bytes.len(), |i| i + 1)
    } else {
        0
    };
    let tail = &bytes[start..];
    let end = if finished {
        tail.len()
    } else {
        tail.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1)
    };
    if end != 0 {
        update_progress(progress, &String::from_utf8_lossy(&tail[..end]));
    }
    Ok(end < tail.len())
}

pub(super) fn update_progress(progress: &Arc<Mutex<Progress>>, text: &str) {
    let show_output = progress.lock().unwrap().show_job_output;
    let (text, counts) = parse_progress(text, show_output);
    let log = show_output.then(|| super::super::jobs::redact(text.as_bytes(), &[]));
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

pub(super) fn parse_progress(raw: &str, show_output: bool) -> (String, Option<(usize, usize)>) {
    use base64::Engine as _;
    let mut out = String::new();
    let mut steps = std::collections::HashMap::<String, bool>::new();
    for line in raw.lines() {
        if let Ok(value) = serde_json::from_str::<Value>(line) {
            let mut handled = false;
            if let Some(vertices) = value["vertexes"].as_array() {
                handled = true;
                for vertex in vertices {
                    let cached = vertex["cached"].as_bool() == Some(true);
                    let finished = !vertex["completed"].is_null();
                    if let Some(id) = vertex["digest"].as_str() {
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
    let counts = (!steps.is_empty()).then(|| {
        (steps.values().filter(|&&complete| complete).count(), steps.len())
    });
    (out, counts)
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
