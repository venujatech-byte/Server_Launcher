use super::*;

pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if let Some(&next) = chars.peek() {
                if next == '[' {
                    chars.next(); // consume '['
                    while let Some(&ch) = chars.peek() {
                        chars.next();
                        if ch >= '@' && ch <= '~' {
                            break;
                        }
                    }
                    continue;
                } else if next == ']' {
                    chars.next(); // consume ']'
                    while let Some(&ch) = chars.peek() {
                        chars.next();
                        if ch == '\x07' || ch == '\x1b' {
                            if ch == '\x1b' && chars.peek() == Some(&'\\') {
                                chars.next();
                            }
                            break;
                        }
                    }
                    continue;
                } else if next == '(' || next == ')' {
                    chars.next();
                    chars.next();
                    continue;
                }
            }
        } else if c != '\r' {
            out.push(c);
        }
    }
    out
}

pub fn push_log_line(
    raw_line: &str,
    logs: &Arc<Mutex<VecDeque<LogEntry>>>,
    max_logs: usize,
    default_kind: LogKind,
) {
    let cleaned = strip_ansi(raw_line);
    let trimmed = cleaned.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return;
    }

    let kind = match default_kind {
        LogKind::Stderr => {
            let lower = trimmed.to_lowercase();
            if lower.contains("warning:") || lower.contains("warn:") {
                LogKind::Warning
            } else {
                LogKind::Stderr
            }
        }
        _ => {
            let lower = trimmed.to_lowercase();
            if lower.contains("error:") || lower.contains("exception") || lower.contains("fatal:") {
                LogKind::Error
            } else if lower.contains("warning:") || lower.contains("warn:") {
                LogKind::Warning
            } else {
                default_kind
            }
        }
    };

    let entry = LogEntry::new(trimmed.to_string(), kind);
    if let Ok(mut l) = logs.lock() {
        if l.len() >= max_logs {
            l.pop_front();
        }
        l.push_back(entry);
    }
}

/// Capture complete output lines while leaving the consumer’s byte stream unchanged.
pub(crate) struct LoggedReader<R> {
    inner: R,
    run: Run,
    stream: Stream,
    pending: Vec<u8>,
    overflow: bool,
}

impl<R> LoggedReader<R> {
    pub(crate) fn new(inner: R, run: Run, stream: Stream) -> Self {
        Self { inner, run, stream, pending: Vec::new(), overflow: false }
    }

    fn finish_line(&mut self) {
        let bytes = self.pending.strip_suffix(b"\r").unwrap_or(&self.pending);
        if self.overflow {
            self.run.line(self.stream, "[Output line exceeded the 1 MiB capture limit]");
        } else {
            self.run.line(self.stream, &String::from_utf8_lossy(bytes));
        }
        self.pending.clear();
        self.overflow = false;
    }
}

impl<R: Read> Read for LoggedReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        // shortcut: cap pathological lines at 1 MiB until capture supports streaming redaction.
        const MAX_LINE_BYTES: usize = 1024 * 1024;
        let size = self.inner.read(buffer)?;
        for part in buffer[..size].split_inclusive(|byte| *byte == b'\n') {
            let line = part.strip_suffix(b"\n");
            let bytes = line.unwrap_or(part);
            if self.pending.len() + bytes.len() <= MAX_LINE_BYTES {
                self.pending.extend_from_slice(bytes);
            } else {
                self.overflow = true;
            }
            if line.is_some() {
                self.finish_line();
            }
        }
        Ok(size)
    }
}

impl<R> Drop for LoggedReader<R> {
    fn drop(&mut self) {
        if !self.pending.is_empty() || self.overflow {
            self.finish_line();
        }
    }
}

pub(crate) fn spawn_logged(
    command: &mut Command,
    run: &Run,
) -> std::io::Result<Child> {
    match command.spawn() {
        Ok(child) => {
            run.started(child.id());
            Ok(child)
        }
        Err(error) => {
            run.finish(None, false);
            run.event(Level::Error, error.to_string());
            Err(error)
        }
    }
}

pub(crate) fn logged_output(
    command: &mut Command,
    source: Source,
    server: Option<&str>,
) -> std::io::Result<std::process::Output> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let run = Run::new(command, source, server);
    let mut child = spawn_logged(command, &run)?;
    let mut stdout = LoggedReader::new(child.stdout.take().expect("piped stdout"), run.clone(), Stream::Stdout);
    let mut stderr = LoggedReader::new(child.stderr.take().expect("piped stderr"), run.clone(), Stream::Stderr);
    thread::scope(|scope| {
        let stdout = scope.spawn(move || {
            let mut bytes = Vec::new();
            stdout.read_to_end(&mut bytes).map(|_| bytes)
        });
        let mut stderr_bytes = Vec::new();
        let stderr_result = stderr.read_to_end(&mut stderr_bytes);
        let status = child.wait();
        run.finish(status.as_ref().ok().copied(), false);
        Ok(std::process::Output {
            status: status?,
            stdout: stdout.join().expect("command output reader")?,
            stderr: stderr_result.map(|_| stderr_bytes)?,
        })
    })
}

pub(crate) fn execute_logged_action(
    command: &mut Command,
    console: Arc<Mutex<VecDeque<LogEntry>>>,
    max_logs: usize,
    server: Option<&str>,
) -> std::io::Result<std::process::ExitStatus> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let run = Run::new(command, Source::Launcher, server);
    let mut child = spawn_logged(command, &run)?;
    if let Some(stdout) = child.stdout.take() {
        spawn_logged_stream_reader(stdout, console.clone(), max_logs, LogKind::Stdout, None, run.clone());
    }
    if let Some(stderr) = child.stderr.take() {
        spawn_logged_stream_reader(stderr, console, max_logs, LogKind::Stderr, None, run.clone());
    }
    let result = child.wait();
    run.finish(result.as_ref().ok().copied(), false);
    if let Err(error) = &result {
        launcher_logs::record(Level::Error, Source::Launcher, server, error.to_string());
    }
    result
}

pub(crate) fn spawn_logged_stream_reader<R: Read + Send + 'static>(
    stream: R,
    logs: Arc<Mutex<VecDeque<LogEntry>>>,
    max_logs: usize,
    default_kind: LogKind,
    repaint: Option<egui::Context>,
    run: Run,
) {
    let stream_kind = if default_kind == LogKind::Stderr { Stream::Stderr } else { Stream::Stdout };
    let stream = LoggedReader::new(stream, run, stream_kind);
    if let Some(repaint) = repaint {
        spawn_stream_reader_with_repaint(stream, logs, max_logs, default_kind, Some(repaint));
    } else {
        spawn_stream_reader(stream, logs, max_logs, default_kind);
    }
}

/// Start the existing logger with a receipt for actual EOF and thread exit.
pub(crate) fn spawn_joinable_logged_stream_reader<R: Read + Send + 'static>(
    stream: R,
    logs: Arc<Mutex<VecDeque<LogEntry>>>,
    max_logs: usize,
    default_kind: LogKind,
    run: Run,
) -> thread::JoinHandle<bool> {
    let stream_kind = if default_kind == LogKind::Stderr { Stream::Stderr } else { Stream::Stdout };
    spawn_joinable_stream_reader(LoggedReader::new(stream, run, stream_kind), logs, max_logs, default_kind, None)
}

pub fn spawn_stream_reader<R: Read + Send + 'static>(
    stream: R,
    logs: Arc<Mutex<VecDeque<LogEntry>>>,
    max_logs: usize,
    default_kind: LogKind,
) {
    spawn_stream_reader_with_repaint(stream, logs, max_logs, default_kind, None);
}

pub fn spawn_stream_reader_with_repaint<R: Read + Send + 'static>(
    stream: R,
    logs: Arc<Mutex<VecDeque<LogEntry>>>,
    max_logs: usize,
    default_kind: LogKind,
    repaint: Option<egui::Context>,
) {
    drop(spawn_joinable_stream_reader(stream, logs, max_logs, default_kind, repaint));
}

fn spawn_joinable_stream_reader<R: Read + Send + 'static>(
    mut stream: R,
    logs: Arc<Mutex<VecDeque<LogEntry>>>,
    max_logs: usize,
    default_kind: LogKind,
    repaint: Option<egui::Context>,
) -> thread::JoinHandle<bool> {
    let push = move |line: &str| {
        if max_logs > 0 {
            push_log_line(line, &logs, max_logs, default_kind.clone());
        }
    };
    let output_ready = move || {
        if let Some(ctx) = &repaint {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
    };
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut pending = Vec::new();

        loop {
            match stream.read(&mut buf) {
                Ok(0) => {
                    // EOF reached: flush any remaining bytes
                    if !pending.is_empty() {
                        let text = String::from_utf8_lossy(&pending);
                        for line in text.split(|c| c == '\n' || c == '\r') {
                            push(line);
                        }
                        output_ready();
                    }
                    break true;
                }
                Ok(n) => {
                    let chunk = &buf[..n];
                    pending.extend_from_slice(chunk);

                    // Check if pending contains any newline or carriage return delimiter
                    if pending.contains(&b'\n') || pending.contains(&b'\r') {
                        let mut last_delim = 0;
                        for (idx, b) in pending.iter().enumerate() {
                            if *b == b'\n' || *b == b'\r' {
                                last_delim = idx + 1;
                            }
                        }

                        let complete_part = String::from_utf8_lossy(&pending[..last_delim]).to_string();
                        for line in complete_part.split(|c| c == '\n' || c == '\r') {
                            push(line);
                        }

                        pending = pending[last_delim..].to_vec();
                        output_ready();
                    } else if pending.len() > 1024 {
                        // Flush long output lines even without newline to prevent stalling
                        let text = String::from_utf8_lossy(&pending).to_string();
                        push(&text);
                        pending.clear();
                        output_ready();
                    }
                }
                Err(_) => {
                    if !pending.is_empty() {
                        let text = String::from_utf8_lossy(&pending);
                        for line in text.split(|c| c == '\n' || c == '\r') {
                            push(line);
                        }
                        output_ready();
                    }
                    break false;
                }
            }
        }
    })
}
