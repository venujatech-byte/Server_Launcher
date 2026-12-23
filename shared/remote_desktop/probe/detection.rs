fn action_error_hint(error: &str) -> Option<&'static str> {
    let message = error
        .chars()
        .take(8192)
        .collect::<String>()
        .to_ascii_lowercase();
    if message.contains("could not get lock")
        || message.contains("unable to acquire")
        || message.contains("lock-frontend")
    {
        Some("The package manager is busy. Let the current update finish, then retry.")
    } else if message.contains("unable to locate package")
        || message.contains("has no installation candidate")
    {
        Some("The package is unavailable from the configured repositories. Check the distribution and repository setup.")
    } else if message.contains("not in the sudoers")
        || message.contains("not allowed to execute")
        || message.contains("sudo is not available")
    {
        Some("This SSH account does not have permission to run the approved administrator command.")
    } else if message.contains("no space left on device") {
        Some("The remote system is out of disk space. Free space before retrying.")
    } else if message.contains("address already in use")
        || message.contains("port is already allocated")
    {
        Some("The requested port is already in use. Rescan the host and choose an available port.")
    } else if message.contains("selinux")
        && (message.contains("denied") || message.contains("avc:"))
    {
        Some("SELinux blocked the service operation. Review the audit log and use the distribution's documented policy; do not disable SELinux.")
    } else if message.contains("no desktop environment")
        || message.contains("unable to start the session")
        || message.contains("failed to start the desktop")
    {
        Some("The remote desktop service needs an installed desktop session. Check the manual instructions before adding one.")
    } else if message.contains("temporary failure resolving")
        || message.contains("could not resolve")
        || message.contains("network is unreachable")
        || message.contains("failed to fetch")
    {
        Some("The remote system could not reach its package source. Check its network and repository configuration.")
    } else if message.contains("unit ") && message.contains("not found") {
        Some("The expected systemd unit is missing. Rescan the host and use the manual instructions if it remains absent.")
    } else if message.contains("timed out") || message.contains("deadline") {
        Some("The remote command timed out. Check the server and retry when it is responsive.")
    } else {
        None
    }
}

fn show_scan_details(ui: &mut egui::Ui, detail: &str, output: &str, palette: &crate::theme::ThemePalette) {
    ui.collapsing("Scan details", |ui| {
        ui.add(egui::Label::new(detail).wrap());
        let tail = output.char_indices().rev().nth(8191).map_or(0, |(offset, _)| offset);
        let output: String = output[tail..].chars()
            .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
            .collect();
        if ui.button("Copy SSH output").clicked() {
            ui.ctx().copy_text(output.clone());
        }
        egui::Frame::none()
            .fill(palette.bg_input)
            .inner_margin(egui::Margin::same(8.0))
            .show(ui, |ui| {
                egui::ScrollArea::both().max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(output).monospace()).extend());
                });
            });
    });
}

fn scan_error_hint(error: &str) -> Option<&'static str> {
    let message = error
        .chars()
        .take(8192)
        .collect::<String>()
        .to_ascii_lowercase();
    if message.contains("permission denied") || message.contains("authentication failed") {
        Some("SSH authentication failed. Check the username, password, key path, and key permissions.")
    } else if message.contains("could not resolve hostname")
        || message.contains("temporary failure in name resolution")
        || message.contains("name or service not known")
    {
        Some("The SSH host name could not be resolved. Check the host address and DNS settings.")
    } else if message.contains("connection refused") {
        Some("The SSH server refused the connection. Check the SSH port and server status.")
    } else if message.contains("timed out") || message.contains("operation timeout") {
        Some("The SSH connection timed out. Check the server and network; a firewall or security-group rule may be blocking it.")
    } else if message.contains("no route to host") || message.contains("network is unreachable") {
        Some("The SSH host is unreachable from this computer. Check its address and network route.")
    } else {
        None
    }
}

fn probe_error_summary(error: &str) -> &'static str {
    let message = error
        .chars()
        .take(8192)
        .collect::<String>()
        .to_ascii_lowercase();
    if message.contains("connection refused") {
        "No service accepted the connection. Check the remote service and port."
    } else if message.contains("timed out") || message.contains("timeout") {
        "The connection timed out. Check the server and network; a firewall or security-group rule may be blocking it."
    } else if message.contains("dns:") {
        "The host name could not be resolved. Check the remote address and DNS settings."
    } else if message.contains("ssh tunnel:") {
        "The SSH tunnel could not reach the remote desktop service. Check SSH access, the detected listener, and the port."
    } else if message.contains("handshake:")
        && (message.contains("unsupported") || message.contains("security type"))
    {
        "The server offered a protocol or security type this client does not support. Check the server's RDP/VNC security settings."
    } else if message.contains("handshake:") {
        "The port answered, but the protocol handshake failed. Confirm that the selected protocol and port match the server."
    } else {
        "The connection check failed. Expand the details to review the reported reason."
    }
}

fn detection_key(host: &crate::config::SshRemoteHost) -> String {
    use sha2::{Digest, Sha256};

    let password_fingerprint = format!("{:x}", Sha256::digest(host.password.as_bytes()));
    let rdp = host.rdp.as_ref();
    let vnc = host.vnc.as_ref();
    let rdp_security = rdp.map_or_else(
        || "none".into(),
        |profile| format!("{:?}", profile.security),
    );
    format!(
        "{}:{}@{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        host.id,
        host.port,
        host.host,
        host.user,
        host.key_path,
        host.credential_ref.as_deref().unwrap_or_default(),
        host.use_agent,
        host.strict_host_key,
        host.remote_cwd,
        password_fingerprint,
        rdp.is_some_and(|profile| profile.enabled),
        rdp.map_or(0, |profile| profile.port),
        rdp_security,
        rdp.is_some_and(|profile| profile.tunnel_via_ssh),
        rdp.map_or("", |profile| profile.gateway.as_str()),
        vnc.is_some_and(|profile| profile.enabled),
        vnc.map_or(0, |profile| profile.port),
        vnc.is_some_and(|profile| profile.tunnel_via_ssh)
    )
}

fn detect_servers(
    host: &crate::config::SshRemoteHost,
    timeout: Duration,
    test_protocol: Option<DesktopProtocol>,
) -> DetectionResult {
    let scan_timeout = timeout.max(super::setup::detect::SERVICE_SCAN_TIMEOUT);
    let mut report = super::setup::detect::scan_for_display(host, scan_timeout)?;
    if report.scan_issue.is_some() {
        return Ok(report);
    }
    if let Some(profile) = host.rdp.as_ref().filter(|profile| profile.enabled) {
        if let Some(port) = if test_protocol == Some(DesktopProtocol::Rdp) {
            Some(profile.port)
        } else {
            detected_port(&report.rdp, DesktopProtocol::Rdp, profile.port)
        } {
            let mut ssh_host = host.clone();
            ssh_host.password.clear();
            let request = ProbeRequest {
                host: host.host.trim().trim_matches(['[', ']']).to_owned(),
                port,
                protocol: DesktopProtocol::Rdp,
                rdp_security: profile.security,
                ssh_host: Some(ssh_host),
                tunnel_via_ssh: profile.tunnel_via_ssh,
                gateway: (!profile.gateway.trim().is_empty()).then(|| profile.gateway.clone()),
                config_path: None,
            };
            report.rdp_handshake = Some(run_with_target(
                &request,
                tunnel_target(&report.rdp.listeners, port),
                timeout,
            ));
        }
    }
    if let Some(profile) = host.vnc.as_ref().filter(|profile| profile.enabled) {
        if let Some(port) = if test_protocol == Some(DesktopProtocol::Vnc) {
            Some(profile.port)
        } else {
            detected_port(&report.vnc, DesktopProtocol::Vnc, profile.port)
        } {
            let mut ssh_host = host.clone();
            ssh_host.password.clear();
            let request = ProbeRequest {
                host: host.host.trim().trim_matches(['[', ']']).to_owned(),
                port,
                protocol: DesktopProtocol::Vnc,
                rdp_security: RdpSecurity::default(),
                ssh_host: Some(ssh_host),
                tunnel_via_ssh: profile.tunnel_via_ssh,
                gateway: None,
                config_path: None,
            };
            report.vnc_handshake = Some(run_with_target(
                &request,
                tunnel_target(&report.vnc.listeners, port),
                timeout,
            ));
        }
    }
    Ok(report)
}

fn detected_port(
    service: &super::setup::model::ServiceInventory,
    protocol: DesktopProtocol,
    configured_port: u16,
) -> Option<u16> {
    let detected_display = (protocol == DesktopProtocol::Vnc)
        .then(|| {
            service
                .displays
                .iter()
                .find(|display| display.port == configured_port)
                .or_else(|| service.displays.iter().min_by_key(|display| display.port))
                .map(|display| display.port)
        })
        .flatten();
    detected_display.or_else(|| {
        let candidates = || service.listeners.iter().filter(|listener| {
            protocol != DesktopProtocol::Vnc || listener.process.as_deref().is_none_or(|name| {
                matches!(name, "Xtigervnc" | "Xvnc" | "tigervncserver" | "vncserver")
            })
        });
        candidates()
            .find(|listener| listener.port == configured_port)
            .or_else(|| candidates().min_by_key(|listener| listener.port))
            .map(|listener| listener.port)
    })
}

fn tunnel_target(
    listeners: &[super::setup::model::Listener],
    port: u16,
) -> Option<std::net::IpAddr> {
    use std::net::{IpAddr, Ipv4Addr};

    let mut specific = None;
    for listener in listeners.iter().filter(|listener| listener.port == port) {
        let address = listener.address.trim_matches(['[', ']']);
        if address == "*" || address == "localhost" {
            return Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
        }
        if let Ok(address) = address.parse::<IpAddr>() {
            if address.is_unspecified() || address.is_loopback() {
                return Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
            }
            specific = Some(address);
        }
    }
    specific
}

pub(crate) fn tunnel_target_for_session(
    host: &crate::config::SshRemoteHost,
    protocol: DesktopProtocol,
    port: u16,
) -> std::net::IpAddr {
    use std::net::{IpAddr, Ipv4Addr};

    let started = Instant::now();
    let budget = Duration::from_secs(5);
    if super::setup::detect::has_local_listener(host, port, budget) {
        return IpAddr::V4(Ipv4Addr::LOCALHOST);
    }
    super::setup::detect::scan(host, budget.saturating_sub(started.elapsed()))
        .ok()
        .and_then(|report| tunnel_target(&report.service(protocol).listeners, port))
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}

fn find_port_suggestion(
    service: &super::setup::model::ServiceInventory,
    protocol: DesktopProtocol,
    configured_port: u16,
) -> Option<u16> {
    let detected = detected_port(service, protocol, configured_port)?;
    (detected != configured_port).then_some(detected)
}
