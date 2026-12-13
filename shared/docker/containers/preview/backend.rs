//! Launch and supervise the SSH forward for a loopback-only container preview.

use super::{SshEngine, Tunnel};
use std::{
    io::{BufRead, BufReader, Read},
    net::{IpAddr, TcpListener},
    process::{Child, Stdio},
    sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc},
    time::{Duration, Instant},
};

pub(super) fn start(
    engine: &SshEngine, remote: (IpAddr, u16), wake: impl Fn() + Send + 'static,
) -> std::io::Result<Tunnel> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let local = listener.local_addr()?.port();
    drop(listener);
    let (ip, port) = remote;
    let forward = match ip {
        IpAddr::V4(ip) => format!("127.0.0.1:{local}:{ip}:{port}"),
        IpAddr::V6(ip) => format!("127.0.0.1:{local}:[{ip}]:{port}"),
    };
    let mut command =
        crate::docker::ssh_engine::build_docker_forward_command(&engine.host, &forward);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let (send, updates) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);

    std::thread::Builder::new().name("docker-tunnel".into()).spawn(move || {
        let Ok(mut child) = command.spawn() else {
            let _ = send.send(Err("Could not start SSH for this preview.".into()));
            wake();
            return;
        };
        let (ready, receive_ready) = mpsc::sync_channel(1);
        let reader = match start_reader(&mut child, local, ready) {
            Ok(reader) => reader,
            Err(error) => {
                let _ = send.send(Err(format!("Could not monitor the SSH preview: {error}")));
                wake();
                return;
            }
        };
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut confirmed = false;
        let error = loop {
            if worker_cancel.load(Ordering::Acquire) {
                crate::docker::stop_stream(&mut child);
                break None;
            }
            match child.try_wait() {
                Ok(Some(_)) => break Some("SSH could not keep the local forward open. Check the saved host and forwarding permissions."),
                Ok(None) => {}
                Err(_) => {
                    crate::docker::stop_stream(&mut child);
                    break Some("Could not check the SSH tunnel process.");
                }
            }
            if !confirmed {
                if receive_ready.try_recv().is_ok() {
                    confirmed = true;
                    if send.send(Ok(local)).is_err() {
                        crate::docker::stop_stream(&mut child);
                        break None;
                    }
                    wake();
                } else if Instant::now() >= deadline {
                    crate::docker::stop_stream(&mut child);
                    break Some("SSH did not confirm the loopback listener before the preview timed out.");
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        if let Some(error) = error {
            let _ = send.send(Err(error.into()));
            wake();
        }
        let _ = reader.join();
    })?;
    Ok(Tunnel {
        cancel,
        updates,
        port: None,
        remote,
    })
}

fn start_reader(
    child: &mut Child, local: u16, ready: mpsc::SyncSender<()>,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    child.stderr.take()
        .ok_or_else(|| std::io::Error::other("SSH diagnostic pipe missing"))
        .and_then(|stderr| std::thread::Builder::new().name("docker-tunnel-reader".into()).spawn(move || {
            let mut stderr = BufReader::new(stderr);
            if listener_ready(&mut stderr, local).unwrap_or(false) {
                let _ = ready.try_send(());
                let _ = std::io::copy(&mut stderr, &mut std::io::sink());
            }
        }))
        .inspect_err(|_| crate::docker::stop_stream(child))
}

#[cfg(unix)]
#[test]
fn missing_preview_reader_reaps_ssh_child() {
    use std::os::unix::process::CommandExt;
    let mut child = std::process::Command::new("sleep").arg("30")
        .stderr(Stdio::null()).process_group(0).spawn().unwrap();
    let (send, _) = mpsc::sync_channel(1);
    assert!(start_reader(&mut child, 8080, send).is_err());
    assert!(child.try_wait().unwrap().is_some());
}

fn listener_ready(reader: &mut impl BufRead, local: u16) -> std::io::Result<bool> {
    let check = format!("debug1: Local forwarding listening on 127.0.0.1 port {local}.");
    let mut addressed = false;
    let mut line = Vec::new();
    loop {
        line.clear();
        if (&mut *reader).take(16 * 1024).read_until(b'\n', &mut line)? == 0 {
            return Ok(false);
        }
        if !line.ends_with(b"\n") {
            // A tail fragment must never count as a fresh SSH diagnostic.
            reader.skip_until(b'\n')?;
            addressed = false;
            continue;
        }
        let line = String::from_utf8_lossy(&line);
        if line.starts_with("debug1: Local forwarding listening") {
            addressed = line.trim_end() == check;
        } else if addressed && line.starts_with("debug1: channel ")
            && line.contains("new port-listener [port listener]") {
            return Ok(true);
        }
    }
}

#[test]
fn preview_requires_complete_listener_records() {
    let records = "debug1: Local forwarding listening on 127.0.0.1 port 8080.\r\n\
                   debug1: channel 0: new port-listener [port listener]\n";
    let ready = |text: &str| listener_ready(&mut text.as_bytes(), 8080).unwrap();
    assert!(ready(records));
    assert!(!ready(records.trim_end()));
    assert!(!ready(&format!("{}{records}", "x".repeat(16 * 1024))));
    assert!(!ready(&records.replace("8080", "8081")));
}
