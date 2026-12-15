impl ServerDetection {
    pub(crate) fn indicator(
        &self,
        host: &crate::config::SshRemoteHost,
        protocol: DesktopProtocol,
    ) -> Option<&'static str> {
        let key = detection_key(host);
        let (_, result, _) = self.last.as_ref().filter(|(tested, _, scanned)| {
            tested == &key && scanned.elapsed() < Duration::from_secs(60)
        })?;
        let Ok(report) = result.as_ref() else { return Some("!") };
        if report.scan_issue.is_some() {
            return Some("◐");
        }
        if let Some(handshake) = report.handshake(protocol) {
            return Some(match (handshake, report.service(protocol).state()) {
                (
                    Ok(_),
                    super::setup::model::ServiceState::RunningSystemd
                    | super::setup::model::ServiceState::RunningManual,
                ) => "●",
                _ => "◐",
            });
        }
        Some(match report.service(protocol).state() {
            super::setup::model::ServiceState::NotInstalled => "○",
            super::setup::model::ServiceState::InstalledStopped
            | super::setup::model::ServiceState::RunningSystemd
            | super::setup::model::ServiceState::RunningManual => "◐",
            super::setup::model::ServiceState::Failed => "!",
            super::setup::model::ServiceState::Unknown => "?",
        })
    }

    pub(crate) fn suggested_port(
        &self,
        host: &crate::config::SshRemoteHost,
        protocol: DesktopProtocol,
        configured_port: u16,
    ) -> Option<u16> {
        let key = detection_key(host);
        let (_, result, _) = self.last.as_ref().filter(|(tested, _, scanned)| {
            tested == &key && scanned.elapsed() < Duration::from_secs(60)
        })?;
        let report = result.as_ref().ok().filter(|report| report.scan_issue.is_none())?;
        find_port_suggestion(
            report.service(protocol),
            protocol,
            configured_port,
        )
    }

    pub(crate) fn retain_scan_after_port_edit(
        &mut self,
        old: &crate::config::SshRemoteHost,
        updated: &crate::config::SshRemoteHost,
        protocol: DesktopProtocol,
    ) {
        if let Some((key, Ok(report), _)) = &mut self.last {
            if *key == detection_key(old) {
                *key = detection_key(updated);
                match protocol {
                    DesktopProtocol::Rdp => report.rdp_handshake = None,
                    DesktopProtocol::Vnc => report.vnc_handshake = None,
                }
            }
        }
    }

    pub(crate) fn take_started_xrdp(
        &mut self,
        host: &crate::config::SshRemoteHost,
    ) -> Option<(u16, bool)> {
        self.started_xrdp.take().and_then(|(key, port, loopback)| {
            (key == detection_key(host)).then_some((port, loopback))
        })
    }

    pub(crate) fn report_desktop_sign_in_error(&mut self, message: Option<String>) {
        self.desktop_sign_in_error = message;
    }

    pub(crate) fn desktop_sign_in_error(&self) -> Option<&str> {
        if self.scan_window_open || self.action_review.is_some() {
            None
        } else {
            self.desktop_sign_in_error.as_deref()
        }
    }

    pub(crate) fn take_action_port_update(
        &mut self,
        host: &crate::config::SshRemoteHost,
        protocol: DesktopProtocol,
    ) -> Option<(u16, bool)> {
        let (action_host_id, key, action_protocol, started, verified_loopback_port) = self.action_port_update.as_ref()?;
        if action_host_id != &host.id || *action_protocol != protocol {
            return None;
        }
        if key != &detection_key(host) {
            self.action_port_update = None;
            return None;
        }
        if self.pending.is_some() && verified_loopback_port.is_none() {
            return None;
        }
        let auto_assign_allowed = match protocol {
            DesktopProtocol::Rdp => host.rdp.as_ref().map_or(true, |profile| {
                (profile.port_auto || profile.port_manual == Some(false))
                    && (verified_loopback_port.is_none() || profile.gateway.trim().is_empty())
            }),
            DesktopProtocol::Vnc => host.vnc.as_ref().map_or(true, |profile| {
                profile.port_auto || profile.port_manual == Some(false)
            }),
        };
        let report = self
            .last
            .as_ref()
            .filter(|(tested, _, scanned)| tested == key && scanned >= started)
            .and_then(|(_, result, _)| result.as_ref().ok())
            .filter(|report| report.scan_issue.is_none());
        let verified = *verified_loopback_port;
        let port = verified.map(|port| (port, true)).or_else(|| report.and_then(|report| {
            let configured = match protocol {
                DesktopProtocol::Rdp => host.rdp.as_ref().map_or(3389, |profile| profile.port),
                DesktopProtocol::Vnc => host.vnc.as_ref().map_or(DEFAULT_VNC_PORT, |profile| profile.port),
            };
            find_port_suggestion(report.service(protocol), protocol, configured).map(|port| (port, false))
        }));
        self.action_port_update = None;
        if auto_assign_allowed {
            port
        } else {
            None
        }
    }

    pub(crate) fn vnc_displays(
        &self,
        host: &crate::config::SshRemoteHost,
    ) -> Vec<super::setup::model::VncDisplay> {
        let key = detection_key(host);
        self.last
            .as_ref()
            .filter(|(tested, _, scanned)| {
                tested == &key && scanned.elapsed() < Duration::from_secs(60)
            })
            .and_then(|(_, result, _)| result.as_ref().ok())
            .filter(|report| report.scan_issue.is_none())
            .map_or_else(Vec::new, |report| report.vnc.displays.clone())
    }

    fn start(
        &mut self,
        host: crate::config::SshRemoteHost,
        key: String,
        timeout: Duration,
        ctx: egui::Context,
    ) {
        self.start_scan(host, key, timeout, ctx, None);
    }

    fn start_scan(
        &mut self,
        host: crate::config::SshRemoteHost,
        key: String,
        timeout: Duration,
        ctx: egui::Context,
        test_protocol: Option<DesktopProtocol>,
    ) {
        let (sender, receiver) = std::sync::mpsc::channel();
        self.vnc_auth_result = None;
        self.pending = Some((key, receiver));
        launcher_core::runtime_work::spawn(move || {
            let _ = sender.send(detect_servers(&host, timeout, test_protocol));
            ctx.request_repaint();
        });
    }
}
