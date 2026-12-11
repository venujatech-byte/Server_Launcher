//! Own the SSH preview tunnel for a selected loopback port.

use crate::docker::SshEngine;
use egui::Ui;
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Read},
    net::{IpAddr, TcpListener},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Preview {
    tunnel: Option<Tunnel>,
    error: Option<String>,
}

struct Tunnel {
    cancel: Arc<AtomicBool>,
    updates: Receiver<Result<u16, String>>,
    port: Option<u16>,
    remote: (IpAddr, u16),
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Preview {
    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn reconcile(&mut self, inspect: Option<&Value>) {
        let Some(tunnel) = &self.tunnel else {
            return;
        };
        let still_bound = inspect
            .filter(|inspect| inspect["State"]["Running"].as_bool() == Some(true))
            .and_then(|inspect| inspect["NetworkSettings"]["Ports"].as_object())
            .is_some_and(|ports| {
                ports.iter().any(|(container_port, bindings)| {
                    bindings.as_array().into_iter().flatten().any(|binding| {
                        let ip = binding["HostIp"].as_str().unwrap_or_default();
                        let port = binding["HostPort"].as_str().unwrap_or_default();
                        loopback_binding(ip, port, container_port) == Some(tunnel.remote)
                    })
                })
            });
        if !still_bound {
            self.close();
        }
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        engine: &SshEngine,
        ip: &str,
        port: &str,
        container_port: &str,
        stale: bool,
    ) {
        let Some(remote) = loopback_binding(ip, port, container_port) else {
            return;
        };
        let mut failed = false;
        if self
            .tunnel
            .as_ref()
            .is_some_and(|tunnel| tunnel.remote == remote)
        {
            let tunnel = self.tunnel.as_mut().unwrap();
            match tunnel.updates.try_recv() {
                Ok(Ok(port)) => {
                    tunnel.port = Some(port);
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url(port)));
                }
                Ok(Err(error)) => {
                    self.error = Some(error);
                    failed = true;
                }
                Err(TryRecvError::Disconnected) => {
                    self.error = Some("SSH preview disconnected.".into());
                    failed = true;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if failed {
            self.tunnel = None;
        }
        if let Some(tunnel) = self
            .tunnel
            .as_ref()
            .filter(|tunnel| tunnel.remote == remote)
        {
            if let Some(port) = tunnel.port {
                if ui.button("Open preview").clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url(port)));
                }
            } else {
                ui.label("Opening SSH tunnel…");
            }
            if ui.button("Close tunnel").clicked() {
                self.close();
            }
        } else if ui
            .add_enabled(
                !stale,
                egui::Button::new(format!("{}  Open via tunnel", crate::lucide::EXTERNAL_LINK)),
            )
            .on_disabled_hover_text("Wait for the engine connection.")
            .clicked()
        {
            self.close();
            match start(ui, engine, remote) {
                Ok(tunnel) => self.tunnel = Some(tunnel),
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(crate::docker::page::theme(ui).danger, error);
        }
    }
}

fn url(port: u16) -> String {
    format!("http://127.0.0.1:{port}/")
}

fn loopback_binding(ip: &str, port: &str, container_port: &str) -> Option<(IpAddr, u16)> {
    if container_port.split_once('/')?.1 != "tcp" {
        return None;
    }
    let ip: IpAddr = ip.parse().ok()?;
    let port = port.parse::<u16>().ok()?;
    (ip.is_loopback() && port > 0).then_some((ip, port))
}

fn start(ui: &Ui, engine: &SshEngine, remote: (IpAddr, u16)) -> std::io::Result<Tunnel> {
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
    let ctx = ui.ctx().clone();
    let (send, updates) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);

    std::thread::Builder::new().name("docker-tunnel".into()).spawn(move || {
        let Ok(mut child) = command.spawn() else {
            let _ = send.send(Err("Could not start SSH for this preview.".into()));
            ctx.request_repaint();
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
                    ctx.request_repaint();
                } else if Instant::now() >= deadline {
                    crate::docker::stop_stream(&mut child);
                    break Some("SSH did not confirm the loopback listener before the preview timed out.");
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        if let Some(error) = error {
            let _ = send.send(Err(error.into()));
            ctx.request_repaint();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_accept_loopback_published_ports_only() {
        assert!(loopback_binding("127.0.0.1", "8080", "80/tcp").is_some());
        assert!(loopback_binding("::1", "80", "80/tcp").is_some());
        assert!(loopback_binding("0.0.0.0", "80", "80/tcp").is_none());
        assert!(loopback_binding("::", "80", "80/tcp").is_none());
        assert!(loopback_binding("192.0.2.5", "80", "80/tcp").is_none());
        assert!(loopback_binding("127.0.0.1", "0", "80/tcp").is_none());
        assert!(loopback_binding("127.0.0.1", "5353", "53/udp").is_none());
    }

    #[test]
    fn preview_closes_when_the_container_no_longer_owns_the_binding() {
        let cancel = Arc::new(AtomicBool::new(false));
        let (_, updates) = mpsc::channel();
        let mut preview = Preview {
            tunnel: Some(Tunnel {
                cancel: Arc::clone(&cancel),
                updates,
                port: Some(50001),
                remote: ("127.0.0.1".parse().unwrap(), 8080),
            }),
            error: None,
        };
        let mut inspect = serde_json::json!({
            "State": { "Running": true },
            "NetworkSettings": { "Ports": {
                "80/tcp": [{ "HostIp": "127.0.0.1", "HostPort": "8080" }]
            } }
        });
        preview.reconcile(Some(&inspect));
        assert!(!cancel.load(Ordering::Acquire));
        inspect["NetworkSettings"]["Ports"] = Value::Null;
        preview.reconcile(Some(&inspect));
        assert!(cancel.load(Ordering::Acquire));
        assert!(preview.tunnel.is_none());
    }
}
