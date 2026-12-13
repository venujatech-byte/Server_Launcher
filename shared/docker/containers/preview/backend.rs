//! Launch and supervise the SSH forward for a loopback-only container preview.

use super::{SshEngine, Tunnel};
use std::{
    io::{BufRead, BufReader, Read},
    net::{IpAddr, TcpListener},
    process::Stdio,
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
        let stderr = child.stderr.take().expect("stderr is piped");
        let (ready, receive_ready) = mpsc::sync_channel(1);
        let reader = std::thread::spawn(move || {
            let mut stderr = BufReader::new(stderr);
            let mut confirmed = false;
            let mut addressed = false;
            let check = format!("Local forwarding listening on 127.0.0.1 port {local}.");
            loop {
                let mut line = Vec::new();
                match (&mut stderr).take(16 * 1024).read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) if !confirmed => {
                        let line = String::from_utf8_lossy(&line);
                        if line.starts_with("debug1: Local forwarding listening") {
                            addressed = line.trim_end().ends_with(&check);
                        } else if addressed && line.starts_with("debug1: channel ")
                            && line.contains("new port-listener [port listener]") {
                            confirmed = true;
                            let _ = ready.try_send(());
                        }
                    }
                    _ => {}
                }
            }
        });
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
