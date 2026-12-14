fn session_persistence_path(
    config_path: &Path,
    host_id: &str,
    protocol: DesktopProtocol,
) -> PathBuf {
    let mut hash = Sha256::new();
    hash.update(host_id.as_bytes());
    hash.update([0]);
    hash.update(protocol.label().as_bytes());
    let digest = hash.finalize();
    let filename = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    config_path.with_file_name(format!("remote-session-{filename}.ron"))
}

fn start_connection(
    host: crate::config::SshRemoteHost,
    config_path: &Path,
    rdp_options: &super::rdp::RuntimeOptions,
    protocol: DesktopProtocol,
    fit_window_size: Option<[u32; 2]>,
    session_password: Option<Zeroizing<String>>,
    ctx: &egui::Context,
) -> Arc<Mutex<Connection>> {
    match protocol {
        DesktopProtocol::Rdp => {
            let monitor_pixels = ctx.input(|input| {
                let viewport = input.viewport();
                let scale = viewport.native_pixels_per_point.unwrap_or(1.0);
                viewport.monitor_size.map(|size| size * scale)
            });
            let monitor_size = monitor_pixels.map(|size| {
                super::rdp::display_dimensions(size.x.round() as u32, size.y.round() as u32)
            });
            super::rdp::start(
                host,
                config_path.to_owned(),
                rdp_options.clone(),
                monitor_size,
                fit_window_size,
                session_password,
                ctx.clone(),
            )
        }
        DesktopProtocol::Vnc => {
            Connection::start(host, config_path.to_owned(), session_password, ctx.clone())
        }
    }
}

impl Viewer {
    fn reconnect(&mut self, ctx: &egui::Context) {
        let Some(host) = self.session_host.clone() else { return };
        #[cfg(any(windows, target_os = "linux"))]
        {
            self.native_keyboard.take();
            self.native_keyboard_attempted = false;
        }
        if let Some(connection) = &self.connection {
            connection.lock().unwrap().stop();
        }
        self.resize_deadline = None;
        if let Some(frame) = self.connection.as_ref()
            .and_then(|connection| connection.lock().unwrap().framebuffer.snapshot())
        {
            self.connection_backdrop = Some(ctx.load_texture(
                "remote-connection-backdrop", blurred_backdrop(&frame), egui::TextureOptions::LINEAR,
            ));
        }
        self.texture = None;
        self.framebuffer = Framebuffer::default();
        self.connection = Some(start_connection(
            host,
            &self.config_path,
            &self.rdp_options,
            self.protocol,
            self.last_window_size,
            self.session_password.clone(),
            ctx,
        ));
        ctx.request_repaint();
    }
}

fn should_close_after_failure(close_on_failure: bool, finished: bool, connected: bool) -> bool {
    close_on_failure && finished && !connected
}

#[cfg(test)]
#[test]
fn close_on_failure_waits_until_retries_finish() {
    assert!(!should_close_after_failure(true, false, false));
    assert!(!should_close_after_failure(true, true, true));
    assert!(should_close_after_failure(true, true, false));
    assert!(!should_close_after_failure(false, true, false));
}

#[cfg(test)]
mod persistence_tests {
    use super::session_persistence_path;
    use crate::remote_desktop::credentials::DesktopProtocol;
    use std::path::Path;

    #[test]
    fn window_state_is_stable_and_isolated_by_host_and_protocol() {
        let config = Path::new("/tmp/servers.json");
        let rdp = session_persistence_path(config, "host-a", DesktopProtocol::Rdp);
        assert_eq!(
            rdp,
            session_persistence_path(config, "host-a", DesktopProtocol::Rdp)
        );
        assert_ne!(
            rdp,
            session_persistence_path(config, "host-b", DesktopProtocol::Rdp)
        );
        assert_ne!(
            rdp,
            session_persistence_path(config, "host-a", DesktopProtocol::Vnc)
        );
        assert_eq!(rdp.parent(), config.parent());
    }
}
