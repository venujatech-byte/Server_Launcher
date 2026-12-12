//! Capture bounded process output and redact it before displaying it.

use super::*;
use zeroize::Zeroizing;

pub enum JobOutput {
    Hidden,
    Redact(Vec<Zeroizing<String>>),
}

impl JobOutput {
    pub(super) fn render(&self, output: &[u8]) -> String {
        match self {
            Self::Hidden => String::new(),
            Self::Redact(secrets) => redact(output, secrets),
        }
    }
}

pub(super) const OUTPUT_LIMIT: usize = 64 * 1024;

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
        if markers.iter().any(|marker| lower.contains(marker)) {
            safe.push_str("[redacted]\n");
        } else {
            safe.push_str(&line);
            safe.push('\n');
        }
    }
    safe.truncate(safe.floor_char_boundary(OUTPUT_LIMIT));
    safe
}

pub(super) struct Tail {
    bytes: Zeroizing<Vec<u8>>,
    clipped: bool,
}

impl Tail {
    pub(super) fn new() -> Self {
        Self {
            bytes: Zeroizing::new(Vec::with_capacity(OUTPUT_LIMIT * 2)),
            clipped: false,
        }
    }

    pub(super) fn append(&mut self, block: &[u8]) {
        let limit = OUTPUT_LIMIT * 2;
        let block = &block[block.len().saturating_sub(limit)..];
        let drop = (self.bytes.len() + block.len()).saturating_sub(limit);
        self.clipped |= drop > 0;
        self.bytes.drain(..drop);
        self.bytes.extend_from_slice(block);
    }

    pub(super) fn complete(&self, finished: bool) -> &[u8] {
        // Truncation may start in the middle of a sensitive line.
        let mut bytes = self.bytes.as_slice();
        if self.clipped {
            bytes = bytes
                .splitn(2, |byte| *byte == b'\n')
                .nth(1)
                .unwrap_or_default();
        }
        if !finished {
            return bytes
                .iter()
                .rposition(|byte| *byte == b'\n')
                .map_or(&[], |last| &bytes[..=last]);
        }
        bytes
    }
}

pub(in crate::docker) fn capture_job(
    mut command: Command,
    timeout: Duration,
    job: &Job,
    policy: JobOutput,
    input: Stdio,
) -> io::Result<Output> {
    command.stdin(input);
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
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    let mut child = job.spawn_engine(&mut command)?;
    drop(command);
    let (sent, received) = mpsc::channel();
    if let Some(mut reader) = reader {
        let job = job.clone();
        if let Err(error) = std::thread::Builder::new()
            .name("docker-job-output".into())
            .spawn(move || {
                let mut tail = Tail::new();
                let mut block = Zeroizing::new([0; 8192]);
                let mut published = None;
                loop {
                    match reader.read(&mut *block) {
                        Ok(0) | Err(_) => break,
                        Ok(size) => tail.append(&block[..size]),
                    }
                    if published
                        .is_none_or(|time: Instant| time.elapsed() >= Duration::from_millis(125))
                    {
                        job.live.lock().unwrap().output = policy.render(tail.complete(false)).into();
                        job.wake();
                        published = Some(Instant::now());
                    }
                }
                let _ = sent.send(policy.render(tail.complete(true)));
            })
        {
            super::super::stop_stream(&mut child);
            return Err(error);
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
