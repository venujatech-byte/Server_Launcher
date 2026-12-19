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

struct LegacyConnectionSource<'a> {
    host: &'a crate::config::SshRemoteHost,
    config_path: &'a Path,
}

enum ConnectionSource {
    Legacy(PathBuf),
    #[cfg(target_os = "linux")]
    ProtectedDirect(Arc<super::session::protected_direct::Client>),
}

impl ConnectionSource {
    fn legacy_path(&self) -> Option<&Path> {
        match self {
            Self::Legacy(path) => Some(path),
            #[cfg(target_os = "linux")]
            Self::ProtectedDirect(_) => None,
        }
    }
}

fn monitor_dimensions(ctx: &egui::Context) -> Option<[u32; 2]> {
    ctx.input(|input| {
        let viewport = input.viewport();
        let scale = viewport.native_pixels_per_point.unwrap_or(1.0);
        viewport.monitor_size.map(|size| size * scale)
    }).map(|size| super::rdp::display_dimensions(size.x.round() as u32, size.y.round() as u32))
}

enum ConnectionAttempt {
    Fresh,
    SessionPassword,
    Reconnect,
}

impl ConnectionAttempt {
    fn options(
        self,
        dynamic_resize: bool,
        last_window_size: Option<[u32; 2]>,
        session_password: Option<&Zeroizing<String>>,
    ) -> (Option<[u32; 2]>, Option<&Zeroizing<String>>) {
        let fit_size = if dynamic_resize { last_window_size } else { None };
        match self {
            Self::Fresh => (fit_size, None),
            Self::SessionPassword => (fit_size, session_password),
            // Existing reconnects retain the last window size even outside Fit Window mode.
            Self::Reconnect => (last_window_size, session_password),
        }
    }
}

impl LegacyConnectionSource<'_> {
    fn start(
        self,
        rdp_options: &super::rdp::RuntimeOptions,
        protocol: DesktopProtocol,
        fit_window_size: Option<[u32; 2]>,
        session_password: Option<Zeroizing<String>>,
        ctx: &egui::Context,
    ) -> Arc<Mutex<Connection>> {
        let host = self.host.clone();
        let config_path = self.config_path.to_owned();
        match protocol {
            DesktopProtocol::Rdp => {
                super::rdp::start(
                    host,
                    config_path,
                    rdp_options.clone(),
                    monitor_dimensions(ctx),
                    fit_window_size,
                    session_password,
                    ctx.clone(),
                )
            }
            DesktopProtocol::Vnc => Connection::start(host, config_path, session_password, ctx.clone()),
        }
    }
}

impl Viewer {
    fn start_connection(
        &self,
        attempt: ConnectionAttempt,
        ctx: &egui::Context,
    ) -> Option<Arc<Mutex<Connection>>> {
        let host = self.session_host.as_ref()?;
        let (fit_size, password) = attempt.options(
            self.dynamic_resize,
            self.last_window_size,
            self.session_password.as_deref(),
        );
        match &self.connection_source {
            ConnectionSource::Legacy(config_path) => Some(LegacyConnectionSource { host, config_path }.start(
                &self.rdp_options, self.protocol, fit_size, password.cloned(), ctx,
            )),
            #[cfg(target_os = "linux")]
            ConnectionSource::ProtectedDirect(authority) if self.protocol == DesktopProtocol::Rdp => Some(
                super::rdp::start_protected(host.clone(), authority.clone(), self.rdp_options.clone(),
                    monitor_dimensions(ctx), fit_size, password.and_then(|_| self.session_password.clone()), ctx.clone())
            ),
            #[cfg(target_os = "linux")]
            ConnectionSource::ProtectedDirect(authority) => Some(
                Connection::start_protected(host.clone(), authority.clone(), password.cloned(), ctx.clone())
            ),
        }
    }

    fn reconnect(&mut self, ctx: &egui::Context) {
        if self.session_host.is_none() {
            return;
        }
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
        self.connection = self.start_connection(ConnectionAttempt::Reconnect, ctx);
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
#[test]
fn connection_attempts_keep_window_sizing_and_use_only_the_session_password() {
    let password = Zeroizing::new(String::from("synthetic session input"));
    for size in [None, Some([912, 624])] {
        for dynamic in [true, false] {
            for session in [None, Some(&password)] {
                let fit = if dynamic { size } else { None };
                let fresh = ConnectionAttempt::Fresh.options(dynamic, size, session);
                let retry = ConnectionAttempt::SessionPassword.options(dynamic, size, session);
                let reconnect = ConnectionAttempt::Reconnect.options(dynamic, size, session);
                assert_eq!(fresh, (fit, None));
                assert_eq!(retry, (fit, session));
                assert_eq!(reconnect, (size, session));
            }
        }
    }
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
