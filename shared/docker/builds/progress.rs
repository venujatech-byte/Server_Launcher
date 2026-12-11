//! Capture bounded Buildx output, redact it, and calculate live progress.

use super::*;
use super::runner::read_preview;

pub(super) fn run_progress(
    mut command: Command,
    input: Option<File>,
    structured_stdout: bool,
    progress: &Arc<Mutex<Progress>>,
    job: &Job,
    timeout: Duration,
) -> io::Result<Output> {
    let capture = tempfile::NamedTempFile::new()?;
    let mut progress_reader = capture.reopen()?;
    let result = tempfile::tempfile()?;
    command
        .stdin(input.map_or_else(Stdio::null, Stdio::from))
        .stdout(Stdio::from(if structured_stdout {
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
            // Read from a separate file position from the child writer.
            let read = (|| {
                progress_reader.seek(SeekFrom::Start(length.saturating_sub(LOG_LIMIT)))?;
                let mut bytes = Vec::new();
                (&mut progress_reader)
                    .take(LOG_LIMIT)
                    .read_to_end(&mut bytes)?;
                Ok::<_, io::Error>(bytes)
            })();
            match read {
                Ok(bytes) => {
                    update_progress(progress, &String::from_utf8_lossy(&bytes));
                    job.wake();
                }
                Err(error) => {
                    super::super::stop_stream(&mut child);
                    return Err(error);
                }
            }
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
    if final_length != seen {
        progress_reader.seek(SeekFrom::Start(final_length.saturating_sub(LOG_LIMIT)))?;
        let text = read_preview(progress_reader, LOG_LIMIT)?;
        update_progress(progress, &text);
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

pub(super) fn update_progress(progress: &Arc<Mutex<Progress>>, text: &str) {
    let mut progress = progress.lock().unwrap();
    if progress.show_job_output {
        progress.log = super::super::jobs::redact(summarize(text).as_bytes(), &[]);
        progress.job_output = Some(progress.log.as_str().into());
    }
    let mut steps = std::collections::HashMap::<String, bool>::new();
    for line in text.lines() {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        for vertex in record["vertexes"].as_array().into_iter().flatten() {
            let Some(id) = vertex["digest"].as_str() else {
                continue;
            };
            let complete =
                !vertex["completed"].is_null() || vertex["cached"].as_bool() == Some(true);
            steps
                .entry(id.to_owned())
                .and_modify(|prior| *prior |= complete)
                .or_insert(complete);
        }
    }
    if !steps.is_empty() {
        let complete = steps.values().filter(|complete| **complete).count();
        let summary = format!(
            "{complete} of {} reported build steps completed",
            steps.len()
        );
        if progress.summary.as_deref() != Some(&summary) {
            progress.mirror(&summary);
            progress.summary = Some(summary);
        }
    } else if let Some(last) = progress
        .job_output
        .as_deref()
        .and_then(|log| {
            log.lines()
                .rfind(|line| !line.trim().is_empty() && *line != "[redacted]")
        })
    {
        let last: String = last.chars().take(240).collect();
        if progress.summary.as_ref() != Some(&last) {
            progress.mirror(&last);
            progress.summary = Some(last);
        }
    }
}

pub(super) fn summarize(raw: &str) -> String {
    use base64::Engine as _;
    let mut out = String::new();
    for line in raw.lines() {
        if let Ok(value) = serde_json::from_str::<Value>(line) {
            let mut handled = false;
            if let Some(vertices) = value["vertexes"].as_array() {
                handled = true;
                for vertex in vertices {
                    if let Some(name) = vertex["name"].as_str() {
                        let error = vertex["error"].as_str().filter(|value| !value.is_empty());
                        let status = if error.is_some() {
                            "Failed"
                        } else if vertex["cached"].as_bool() == Some(true) {
                            "Cached"
                        } else if !vertex["completed"].is_null() {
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
            if let Some(logs) = value["logs"].as_array() {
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
        append_text(&mut out, line);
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
