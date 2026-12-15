//! Capture bounded process output and redact it before displaying it.

use super::*;
use zeroize::Zeroizing;

pub enum JobOutput {
    Hidden,
    Redact(Vec<Zeroizing<String>>),
}

impl JobOutput {
    pub(super) fn read_tail(&self, mut reader: impl Read, job: &Job) -> (String, bool) {
        let mut tail = Tail::default();
        let mut block = Zeroizing::new([0; 8192]);
        let mut published = None;
        loop {
            match reader.read(&mut *block) {
                Ok(0) => return (self.render(tail.complete(true)), true),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    // A partial record may still be missing its sensitive marker.
                    let mut text = self.render(tail.complete(false));
                    let warning = "Docker output capture was interrupted.\n";
                    text.truncate(text.floor_char_boundary(OUTPUT_LIMIT - warning.len()));
                    text.push_str(warning);
                    return (text, false);
                }
                Ok(size) => tail.append(&block[..size]),
            }
            if published
                .is_none_or(|time: Instant| time.elapsed() >= Duration::from_millis(125))
            {
                job.live.lock().unwrap().output = self.render(tail.complete(false)).into();
                job.wake();
                published = Some(Instant::now());
            }
        }
    }

    pub(super) fn render(&self, output: &[u8]) -> String {
        match self {
            Self::Hidden => String::new(),
            Self::Redact(secrets) => redact(output, secrets),
        }
    }
}

pub(super) fn combined_output(build: Option<&Arc<str>>, stored: &Arc<str>) -> Arc<str> {
    match build.filter(|text| !text.trim().is_empty()) {
        Some(text) if !stored.trim().is_empty() && text.trim() != stored.trim() => {
            Arc::from(format!("{text}\n{stored}"))
        }
        Some(text) => Arc::clone(text),
        None => Arc::clone(stored),
    }
}

pub(super) const OUTPUT_LIMIT: usize = 64 * 1024;

pub(in crate::docker) fn sensitive(lower: &str) -> bool {
    let markers = [
        "password",
        "passwd",
        "passphrase",
        "token",
        "authorization",
        "credential",
        "secret",
        "private key",
        "api_key",
        "api-key",
        "://",
    ];
    markers.iter().any(|marker| lower.contains(marker))
}

pub(in crate::docker) fn redact(output: &[u8], secrets: &[Zeroizing<String>]) -> String {
    let mut text = Zeroizing::new(String::from_utf8_lossy(output).into_owned());
    for secret in secrets.iter().filter(|value| !value.is_empty()) {
        text = Zeroizing::new(text.replace(secret.as_str(), "[redacted]"));
    }
    let mut safe = String::new();
    let mut key_block = false;
    for line in text.lines() {
        let line = Zeroizing::new(line
            .chars()
            .filter(|ch| !ch.is_control() || *ch == '\t')
            .collect::<String>());
        let lower = Zeroizing::new(line.to_ascii_lowercase());
        if lower.contains("-----begin") && lower.contains("private key") {
            key_block = true;
            safe.push_str("[redacted]\n");
            continue;
        }
        if key_block {
            if lower.contains("-----end") && lower.contains("private key") {
                key_block = false;
            }
            continue;
        }
        if sensitive(&lower) {
            safe.push_str("[redacted]\n");
        } else {
            safe.push_str(&line);
            safe.push('\n');
        }
    }
    // Cut only after masking, so a discarded header cannot expose a key body.
    if safe.len() > OUTPUT_LIMIT {
        let start = safe.len() - OUTPUT_LIMIT - 1;
        if let Some(newline) = safe.as_bytes()[start..].iter().position(|&b| b == b'\n') {
            safe.drain(..=start + newline);
        }
    }
    safe
}

pub(in crate::docker) struct Tail {
    bytes: Zeroizing<Vec<u8>>,
    line_start: usize,
    oversized: bool,
    header_prefix: Zeroizing<[u8; 10]>,
    private_key: bool,
}

impl Default for Tail {
    fn default() -> Self {
        Self {
            bytes: Zeroizing::new(Vec::with_capacity(OUTPUT_LIMIT * 2)),
            line_start: 0,
            oversized: false,
            header_prefix: Zeroizing::new([0; 10]),
            private_key: false,
        }
    }
}

impl Tail {
    pub(in crate::docker) fn append(&mut self, block: &[u8]) {
        for part in block.split_inclusive(|&byte| byte == b'\n') {
            let complete = part.ends_with(b"\n");
            if self.oversized || self.bytes.len() - self.line_start + part.len() > OUTPUT_LIMIT {
                // A discarded line can still introduce a multi-line private key.
                for &byte in self.bytes[self.line_start..].iter().chain(part) {
                    if byte.is_ascii() && !byte.is_ascii_control() {
                        self.header_prefix.rotate_left(1);
                        self.header_prefix[9] = byte.to_ascii_lowercase();
                        if &*self.header_prefix == b"-----begin" {
                            self.private_key = true;
                            break;
                        }
                    }
                }
                if complete {
                    self.header_prefix.fill(0);
                }
                self.bytes.truncate(self.line_start);
                self.oversized = !complete;
                continue;
            }
            if self.bytes.len() + part.len() > OUTPUT_LIMIT * 2 {
                // Evict whole records, keeping the unfinished line intact.
                let cut = self.bytes[OUTPUT_LIMIT..self.line_start].iter()
                    .position(|&byte| byte == b'\n').map_or(self.line_start, |i| OUTPUT_LIMIT + i + 1);
                self.bytes.drain(..cut);
                self.line_start -= cut;
            }
            self.bytes.extend_from_slice(part);
            if complete {
                // Mask before eviction so losing the header cannot expose the key body.
                let line = &self.bytes[self.line_start..];
                if self.private_key || line.contains(&b'-') {
                    let mut lower = Zeroizing::new(String::from_utf8_lossy(line).into_owned());
                    lower.retain(|ch| !ch.is_control() || ch == '\t');
                    lower.make_ascii_lowercase();
                    if self.private_key {
                        self.private_key = !(lower.contains("-----end") && lower.contains("private key"));
                        self.bytes.truncate(self.line_start);
                    } else if lower.contains("-----begin") && lower.contains("private key") {
                        self.private_key = true;
                        self.bytes.truncate(self.line_start);
                        self.bytes.extend_from_slice(b"[redacted]\n");
                    }
                }
                self.line_start = self.bytes.len();
            }
        }
    }

    pub(in crate::docker) fn complete(&self, finished: bool) -> &[u8] {
        if finished && !self.private_key {
            &self.bytes
        } else {
            &self.bytes[..self.line_start]
        }
    }
}

pub(in crate::docker) fn capture_job(
    mut command: Command,
    timeout: Duration,
    job: &Job,
    policy: JobOutput,
    input: Option<Stdio>,
    archive: Option<Stdio>,
) -> io::Result<Output> {
    if let Some(input) = input {
        command.stdin(input);
    }
    let reader = if matches!(policy, JobOutput::Hidden) {
        command.stdout(Stdio::null()).stderr(Stdio::null());
        None
    } else {
        let (reader, writer) = io::pipe()?;
        command
            .stdout(Stdio::from(writer.try_clone()?))
            .stderr(Stdio::from(writer));
        Some(reader)
    };
    // Image save sends binary stdout directly to the reviewed destination.
    if let Some(file) = archive {
        command.stdout(file);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    let mut child = job.spawn_engine(&mut command)?;
    drop(command);
    let (sent, received) = mpsc::channel();
    if let Some(reader) = reader {
        let mut progress = job.clone();
        // The worker owns a presentation handle, not the tracker that joins it.
        progress.local_capture = None;
        match std::thread::Builder::new()
            .name("docker-job-output".into())
            .spawn(move || {
                let (output, eof) = policy.read_tail(reader, &progress);
                let _ = sent.send(output);
                eof
            })
        {
            Ok(reader) => {
                if let Some(receipts) = &job.local_capture {
                    receipts.track(reader);
                }
            }
            Err(error) => {
                if let Some(receipts) = &job.local_capture {
                    receipts.unconfirmed();
                }
                super::super::stop_stream(&mut child);
                return Err(error);
            }
        }
    } else {
        let _ = sent.send(String::new());
    }
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if !job.cancel_requested() && started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(50))
            }
            result => {
                // Existing cancellation/timeout cleanup keeps its result.
                // It is not the independently observed exit receipt.
                if let Some(receipts) = &job.local_capture {
                    receipts.unconfirmed();
                }
                super::super::stop_stream(&mut child);
                return Err(result.err().unwrap_or_else(|| {
                    if job.cancel_requested() {
                        io::ErrorKind::Interrupted.into()
                    } else {
                        io::ErrorKind::TimedOut.into()
                    }
                }));
            }
        }
    };
    let stdout = received
        .recv_timeout(Duration::from_millis(250))
        .unwrap_or_default()
        .into_bytes();
    Ok(Output {
        status,
        stdout,
        stderr: Vec::new(),
    })
}
