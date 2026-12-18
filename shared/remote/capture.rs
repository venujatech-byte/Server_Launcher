use super::{tailscale_ssh_check, Command, Level, Run, Source, SshRemoteHost, TransferCapture};

// OpenSSH's ConnectTimeout covers the handshake, not the remote command.
pub(crate) fn ssh_probe_output(
    host: Option<&SshRemoteHost>,
    command: Command,
    timeout: std::time::Duration,
) -> std::io::Result<std::process::Output> {
    ssh_probe_output_cancellable(host, command, timeout, None)
}

pub(crate) fn ssh_probe_output_cancellable(
    host: Option<&SshRemoteHost>,
    command: Command,
    timeout: std::time::Duration,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> std::io::Result<std::process::Output> {
    ssh_probe_output_with_limit(host, command, timeout, cancel, 4 * 1024 * 1024)
}

pub(crate) fn ssh_probe_output_with_limit(
    host: Option<&SshRemoteHost>,
    command: Command,
    timeout: std::time::Duration,
    cancel: Option<&std::sync::atomic::AtomicBool>,
    max_output: u64,
) -> std::io::Result<std::process::Output> {
    capture_probe(host, command, timeout, cancel, max_output, None)
}

pub(crate) fn ssh_file_transfer_output(
    host: Option<&SshRemoteHost>,
    command: Command,
    timeout: std::time::Duration,
    cancel: Option<&std::sync::atomic::AtomicBool>,
    proof: &TransferCapture,
) -> std::io::Result<std::process::Output> {
    capture_probe(host, command, timeout, cancel, 4 * 1024 * 1024, Some(proof))
}

fn capture_probe(
    host: Option<&SshRemoteHost>,
    command: Command,
    timeout: std::time::Duration,
    cancel: Option<&std::sync::atomic::AtomicBool>,
    max_output: u64,
    proof: Option<&TransferCapture>,
) -> std::io::Result<std::process::Output> {
    let run = match host {
        Some(host) => {
            let run = Run::remote(&command, Source::System, &host.id, Some(&host.name));
            crate::ssh_credentials::redact_host_secret(&run, &host);
            run
        }
        None => Run::new(&command, Source::System, None),
    };
    capture_inner(command, timeout, cancel, None, None, max_output, false, false, Some(run), None, None, proof)
}

pub(crate) fn ssh_probe_output_with_diagnostics(
    host: &SshRemoteHost,
    command: Command,
    timeout: std::time::Duration,
    input: Option<&[u8]>,
    partial: &mut (Vec<u8>, Vec<u8>),
) -> std::io::Result<std::process::Output> {
    let run = Run::remote(&command, Source::System, &host.id, Some(&host.name));
    crate::ssh_credentials::redact_host_secret(&run, &host);
    ssh_probe_output_inner(command, timeout, None, input, Some(partial), 4 * 1024 * 1024, false, false, Some(run), None, None)
}

pub(crate) fn docker_capture(
    command: Command,
    timeout: std::time::Duration,
    cancel: Option<&std::sync::atomic::AtomicBool>,
    input: Option<&[u8]>,
    partial: Option<&mut (Vec<u8>, Vec<u8>)>,
    max_output: u64,
    run: Option<Run>,
    phase: Option<&mut crate::docker::SshReadDeadline>,
) -> std::io::Result<std::process::Output> {
    ssh_probe_output_inner(command, timeout, cancel, input, partial, max_output, true, false, run, None, phase)
}

pub(super) fn ssh_probe_output_inner(
    command: Command,
    timeout: std::time::Duration,
    cancel: Option<&std::sync::atomic::AtomicBool>,
    input: Option<&[u8]>,
    partial: Option<&mut (Vec<u8>, Vec<u8>)>,
    max_output: u64,
    docker_capture_mode: bool,
    open_ssh_auth_prompt: bool,
    run: Option<Run>,
    progress: Option<&dyn Fn(u64)>,
    phase: Option<&mut crate::docker::SshReadDeadline>,
) -> std::io::Result<std::process::Output> {
    capture_inner(
        command, timeout, cancel, input, partial, max_output, docker_capture_mode,
        open_ssh_auth_prompt, run, progress, phase, None,
    )
}

fn capture_inner(
    mut command: Command,
    timeout: std::time::Duration,
    cancel: Option<&std::sync::atomic::AtomicBool>,
    input: Option<&[u8]>,
    partial: Option<&mut (Vec<u8>, Vec<u8>)>,
    max_output: u64,
    docker_capture_mode: bool,
    open_ssh_auth_prompt: bool,
    run: Option<Run>,
    progress: Option<&dyn Fn(u64)>,
    phase: Option<&mut crate::docker::SshReadDeadline>,
    proof: Option<&TransferCapture>,
) -> std::io::Result<std::process::Output> {
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    // Files avoid pipe backpressure and can be read even if a descendant inherited a handle.
    let mut stdout = tempfile::tempfile()?;
    let (mut stderr, mut auth_prompt, mut phase_reader) = if let Some(phase) = phase {
        let capture = tempfile::NamedTempFile::new()?;
        let reader = capture.reopen()?;
        (capture.into_file(), None, Some((phase, reader)))
    } else if open_ssh_auth_prompt {
        // The monitor needs a separate cursor while the SSH process appends to stderr.
        let capture = tempfile::NamedTempFile::new()?;
        let monitor = tailscale_ssh_check::TailscaleCheck::new(capture.reopen()?);
        (capture.into_file(), Some(monitor), None)
    } else {
        (tempfile::tempfile()?, None, None)
    };
    if let Some(input) = input {
        // A file lets SSH read the script without blocking the probe timeout on pipe writes.
        let mut file = tempfile::tempfile()?;
        file.write_all(input)?;
        file.seek(SeekFrom::Start(0))?;
        command.stdin(Stdio::from(file));
    } else if !docker_capture_mode {
        // Docker commands already own their stdin, including the sudo credential pipe.
        command.stdin(Stdio::null());
    }
    command.stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }

    let cancelled = || cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed));
    if cancelled() {
        return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "Transfer cancelled"));
    }
    // Probe output can be structured device data or a credentials handshake.
    // Keep the execution metadata without publishing those private payloads.
    let mut child = match &run {
        Some(run) => crate::service::spawn_logged(&mut command, run)?,
        None => command.spawn()?,
    };
    if let Some(proof) = proof {
        proof.spawned();
    }
    let mut deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(report) = progress {
            if let Ok(metadata) = stdout.metadata() {
                report(metadata.len());
            }
        }
        if !cancelled() {
            if let Some(monitor) = &mut auth_prompt {
                let _ = monitor.read(&mut [0; 4096]);
                if monitor.offered() {
                    deadline = deadline.max(Instant::now() + Duration::from_secs(120));
                    auth_prompt = None;
                }
            }
        }
        let too_large = docker_capture_mode
            && [&stdout, &stderr].into_iter().any(|file| {
                file.metadata().is_ok_and(|metadata| metadata.len() > max_output)
            });
        if !too_large {
            if let Some((phase, reader)) = &mut phase_reader {
                phase.observe(reader, Instant::now());
                deadline = phase.deadline;
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if let Some(proof) = proof {
                    proof.reaped(Some(status));
                }
                if let Some(run) = &run {
                    run.finish(Some(status), false);
                }
                break Ok(status);
            }
            Ok(None) if !too_large && Instant::now() < deadline && !cancelled() => std::thread::sleep(Duration::from_millis(25)),
            result => {
                #[cfg(unix)]
                unsafe {
                    // The unreaped child owns the process-group ID, including when wrapped by sshpass.
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.kill();
                let status = child.wait().ok();
                if let Some(proof) = proof {
                    proof.reaped(status);
                }
                if let Some(run) = &run {
                    run.finish(status, true);
                }
                break Err(result.err().unwrap_or_else(|| {
                    if cancelled() {
                        std::io::Error::new(std::io::ErrorKind::Interrupted, "Transfer cancelled")
                    } else if too_large {
                        std::io::Error::new(std::io::ErrorKind::FileTooLarge, "Docker command output exceeded the configured limit")
                    } else {
                        std::io::Error::new(std::io::ErrorKind::TimedOut, "SSH probe exceeded its deadline")
                    }
                }));
            }
        }
    };

    let read_output = |file: &mut std::fs::File| -> std::io::Result<Vec<u8>> {
        file.seek(SeekFrom::Start(0))?;
        let mut bytes = Vec::new();
        file.take(max_output + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_output {
            return Err(if docker_capture_mode {
                std::io::Error::new(std::io::ErrorKind::FileTooLarge, "Docker command output exceeded the configured limit")
            } else {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "SSH command output exceeded the configured limit")
            });
        }
        Ok(bytes)
    };
    let output = status.and_then(|status| {
        Ok(std::process::Output { status, stdout: read_output(&mut stdout)?, stderr: read_output(&mut stderr)? })
    });
    if let (true, Some(partial)) = (output.is_err(), partial) {
        let tail = |file: &mut std::fs::File| -> std::io::Result<Vec<u8>> {
            const LIMIT: u64 = 8193;
            let length = file.metadata()?.len();
            file.seek(SeekFrom::Start(length.saturating_sub(LIMIT)))?;
            let mut bytes = Vec::new();
            file.take(LIMIT).read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        *partial = (tail(&mut stdout).unwrap_or_default(), tail(&mut stderr).unwrap_or_default());
    }
    if let (Some(run), Err(error)) = (&run, &output) {
        run.event(Level::Warn, error.to_string());
    }
    output
}
