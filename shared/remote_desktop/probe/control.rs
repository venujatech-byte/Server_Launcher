fn menu_request(
    host: &crate::config::SshRemoteHost,
    protocol: DesktopProtocol,
    config_path: &std::path::Path,
) -> Option<ProbeRequest> {
    let (port, rdp_security, tunnel_via_ssh, gateway) = match protocol {
        DesktopProtocol::Rdp => match host.rdp.as_ref().filter(|profile| profile.enabled) {
            Some(profile) => (
                profile.port,
                profile.security,
                profile.tunnel_via_ssh,
                (!profile.gateway.trim().is_empty()).then(|| profile.gateway.clone()),
            ),
            None => return None,
        },
        DesktopProtocol::Vnc => match host.vnc.as_ref().filter(|profile| profile.enabled) {
            Some(profile) => (
                profile.port,
                RdpSecurity::Auto,
                profile.tunnel_via_ssh,
                None,
            ),
            None => return None,
        },
    };
    let mut ssh_host = host.clone();
    ssh_host.password.clear();
    Some(ProbeRequest {
        host: host.host.trim().trim_matches(['[', ']']).into(),
        port,
        protocol,
        rdp_security,
        ssh_host: Some(ssh_host),
        tunnel_via_ssh,
        gateway,
        config_path: Some(config_path.to_owned()),
    })
}

pub(crate) fn test_from_menu(
    ctx: &egui::Context,
    host: &crate::config::SshRemoteHost,
    protocol: DesktopProtocol,
    config_path: &std::path::Path,
    timeout: Duration,
) {
    let Some(request) = menu_request(host, protocol, config_path) else { return };
    let result_id = probe_result_id(&host.id, protocol);
    let pending_id = result_id.with("pending");
    let start = ctx.data_mut(|data| {
        if data.get_temp::<ProbeRequest>(pending_id).as_ref() == Some(&request) {
            return false;
        }
        data.insert_temp(pending_id, request.clone());
        true
    });
    if start {
        let ctx = ctx.clone();
        launcher_core::runtime_work::spawn(move || {
            let result = run(&request, timeout);
            ctx.data_mut(|data| {
                if data.get_temp::<ProbeRequest>(pending_id).as_ref() == Some(&request) {
                    data.remove::<ProbeRequest>(pending_id);
                    data.insert_temp(result_id, (request, result));
                }
            });
            ctx.request_repaint();
        });
    }
}

pub(crate) fn menu_status(
    ctx: &egui::Context,
    host: &crate::config::SshRemoteHost,
    protocol: DesktopProtocol,
    config_path: &std::path::Path,
) -> (&'static str, Option<String>) {
    let Some(request) = menu_request(host, protocol, config_path) else { return ("○ Not configured", None) };
    let result_id = probe_result_id(&host.id, protocol);
    if ctx.data(|data| data.get_temp::<ProbeRequest>(result_id.with("pending"))).as_ref() == Some(&request) {
        return ("Checking…", None);
    }
    let last = ctx.data_mut(|data| {
        data.get_temp::<(ProbeRequest, ProbeResult)>(probe_result_id(&host.id, protocol))
    });
    if let Some((_, result)) = last.filter(|(tested, _)| tested == &request) {
        return match result {
            Ok(info) => ("● Reachable", Some(info)),
            Err(error) => ("◐ Unreachable", Some(error)),
        };
    }
    ("○ Not tested", None)
}

fn probe_result_id(host_id: &str, protocol: DesktopProtocol) -> egui::Id {
    egui::Id::new(("remote_desktop_probe_result", host_id, protocol as u8))
}

type ProbeResult = Result<String, String>;

#[derive(Default)]
pub(crate) struct ProbeControl {
    pending: Option<(ProbeRequest, std::sync::mpsc::Receiver<ProbeResult>)>,
    last: Option<(ProbeRequest, ProbeResult)>,
}

impl ProbeControl {
    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        request: Option<ProbeRequest>,
        unavailable: &str,
        timeout: Duration,
        palette: &crate::theme::ThemePalette,
    ) {
        if let Some((tested, receiver)) = &self.pending {
            use std::sync::mpsc::TryRecvError;
            let result = match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => {
                    Some(Err("The connection check stopped unexpectedly.".into()))
                }
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                ui.ctx().data_mut(|data| {
                    data.insert_temp(
                        probe_result_id(
                            tested
                                .ssh_host
                                .as_ref()
                                .map_or(tested.host.as_str(), |host| host.id.as_str()),
                            tested.protocol,
                        ),
                        (tested.clone(), result.clone()),
                    );
                });
                self.last = Some((tested.clone(), result));
                self.pending = None;
            }
        }

        let enabled = self.pending.is_none() && request.is_some();
        let ctx = ui.ctx().clone();
        let status = if self.pending.is_some() {
            kit::TestStatus::Checking
        } else if request.is_none() {
            kit::TestStatus::Unavailable(unavailable)
        } else if let Some((_, result)) = self
            .last
            .as_ref()
            .filter(|(tested, _)| request.as_ref() == Some(tested))
        {
            match result {
                Ok(info) => kit::TestStatus::Success(format!("Protocol reachable · {info}")),
                Err(error) => kit::TestStatus::Failure {
                    text: probe_error_summary(error).to_owned(),
                    tooltip: error.clone(),
                },
            }
        } else {
            kit::TestStatus::None
        };

        ui.horizontal(|ui| {
            kit::test_status(
                ui,
                palette,
                egui::RichText::new(format!("{} Test Connection", crate::lucide::ZAP))
                    .size(11.5)
                    .color(palette.text_primary)
                    .into(),
                enabled,
                status,
                move || {
                    if let Some(request) = request {
                        let (sender, receiver) = std::sync::mpsc::channel();
                        let target = request.clone();
                        self.pending = Some((request, receiver));
                        let ctx = ctx.clone();
                        launcher_core::runtime_work::spawn(move || {
                            let _ = sender.send(run(&target, timeout));
                            ctx.request_repaint();
                        });
                    }
                },
            );
        });
    }
}
