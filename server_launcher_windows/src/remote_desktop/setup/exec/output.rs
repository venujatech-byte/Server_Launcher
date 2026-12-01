//! Stream installer output without writing it to disk.
use std::{
    io::{self, BufReader, Read, Write},
    process::{Command, Output, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
use zeroize::{Zeroize, Zeroizing};

const MAX_LINE: usize = 8 * 1024;
const MAX_EVENTS: usize = 512;

pub(in crate::remote_desktop) fn run(
    mut command: Command,
    timeout: Duration,
    input: &[u8],
    secret: Option<&str>,
    mut emit: impl FnMut(String),
) -> io::Result<Output> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn()?;
    let (send, receive) = mpsc::sync_channel(32);
    if let Some(stdout) = child.stdout.take() {
        spawn_reader(stdout, false, send.clone(), secret);
    }
    if let Some(stderr) = child.stderr.take() {
        spawn_reader(stderr, true, send.clone(), secret);
    }
    drop(send);
    let mut status = None;
    let deadline = Instant::now() + timeout;
    let mut last_stdout = Vec::new();
    let mut last_stderr = Vec::new();
    let mut events = 0;
    let result = (|| {
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(input)?;
        }
        let mut streams_closed = false;
        loop {
            if status.is_none() {
                status = child.try_wait()?;
            }
            if let Some(status) = status.filter(|_| streams_closed) {
                // Successful output has already been sent to the UI.
                return Ok(Output {
                    status,
                    stdout: if status.success() {
                        Vec::new()
                    } else {
                        last_stdout
                    },
                    stderr: if status.success() {
                        Vec::new()
                    } else {
                        last_stderr
                    },
                });
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "SSH action exceeded its deadline",
                ));
            }
            let wait = remaining.min(Duration::from_millis(25));
            if streams_closed {
                std::thread::sleep(wait);
                continue;
            }
            match receive.recv_timeout(wait) {
                Ok((stderr, line)) => {
                    let tail = if stderr {
                        &mut last_stderr
                    } else {
                        &mut last_stdout
                    };
                    tail.clear();
                    tail.extend_from_slice(line.as_bytes());
                    if events < MAX_EVENTS {
                        emit(line);
                        events += 1;
                    } else if events == MAX_EVENTS {
                        emit("Output limit reached. The command is still running.".into());
                        events += 1;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => streams_closed = true,
            }
        }
    })();
    if result.is_err() && status.is_none() {
        #[cfg(unix)]
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn spawn_reader(
    reader: impl Read + Send + 'static,
    stderr: bool,
    send: mpsc::SyncSender<(bool, String)>,
    secret: Option<&str>,
) {
    let secret = secret.map(|value| Zeroizing::new(value.to_owned()));
    std::thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut chunk = Zeroizing::new([0; 4096]);
        let mut line = Zeroizing::new(Vec::new());
        let mut overflow = false;
        let forward = |line: &[u8], overflow, ending: Option<u8>| {
            if overflow {
                return send
                    .send((stderr, "[Long output line omitted]".into()))
                    .is_ok();
            }
            let message = String::from_utf8_lossy(line);
            let mut message = super::redact_secret(&message, secret.as_deref().map(String::as_str));
            if let Some(ending) = ending {
                message.push(ending as char);
            }
            send.send((stderr, message)).is_ok()
        };
        let mut pending_cr = false;
        while let Ok(count) = reader.read(&mut *chunk) {
            if count == 0 {
                break;
            }
            for &byte in &chunk[..count] {
                if pending_cr {
                    let ending = if byte == b'\n' { b'\n' } else { b'\r' };
                    if (!line.is_empty() || overflow) && !forward(&line, overflow, Some(ending)) {
                        return;
                    }
                    line.zeroize();
                    overflow = false;
                    pending_cr = false;
                    if byte == b'\n' {
                        continue;
                    }
                }
                match byte {
                    b'\r' => pending_cr = true,
                    b'\n' => {
                        if (!line.is_empty() || overflow) && !forward(&line, overflow, Some(b'\n'))
                        {
                            return;
                        }
                        line.zeroize();
                        overflow = false;
                    }
                    _ if line.len() < MAX_LINE => line.push(byte),
                    _ => overflow = true,
                }
            }
        }
        if pending_cr {
            if (!line.is_empty() || overflow) && !forward(&line, overflow, Some(b'\r')) {
                return;
            }
            line.zeroize();
            overflow = false;
        }
        if !line.is_empty() || overflow {
            forward(&line, overflow, None);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_preserves_progress_and_newline_terminators() {
        let (send, receive) = mpsc::sync_channel(8);
        spawn_reader(
            io::Cursor::new(b"10%\r20%\r\nfinished\nlast".to_vec()),
            false,
            send,
            None,
        );

        let output: Vec<_> = receive.into_iter().map(|(_, line)| line).collect();
        assert_eq!(output, ["10%\r", "20%\n", "finished\n", "last"]);
    }
}
