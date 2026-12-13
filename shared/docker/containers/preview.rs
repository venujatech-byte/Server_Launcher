//! Own the SSH preview tunnel for a selected loopback port.

mod backend;

use crate::docker::SshEngine;
use egui::Ui;
use serde_json::Value;
use std::{
    net::IpAddr,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, TryRecvError},
        Arc,
    },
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
            let ctx = ui.ctx().clone();
            match backend::start(engine, remote, move || ctx.request_repaint()) {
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
    fn parse(value: &str) -> Option<u16> {
        if !value.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        value.parse().ok().filter(|p| *p != 0)
    }
    parse(container_port.strip_suffix("/tcp")?)?;
    let ip: IpAddr = ip.parse().ok()?;
    ip.is_loopback().then_some((ip, parse(port)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn previews_accept_loopback_published_ports_only() {
        assert!(loopback_binding("127.0.0.1", "8080", "80/tcp").is_some());
        for bad in ["", "0", "65536", "x", "+80"] {
            assert!(loopback_binding("127.0.0.1", "80", &format!("{bad}/tcp")).is_none());
            assert!(loopback_binding("127.0.0.1", bad, "80/tcp").is_none());
        }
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
