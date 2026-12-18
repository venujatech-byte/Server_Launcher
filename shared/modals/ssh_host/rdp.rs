fn render_ssh_host_rdp_tab(
    ui: &mut egui::Ui,
    state: &mut SshHostModalState,
    palette: &ThemePalette,
    timeout_seconds: u32,
    desktop_defaults: &crate::config::RemoteDesktopSettings,
    config_path: &std::path::Path,
    legacy: bool,
    action: &mut ModalAction,
) {
    use crate::remote_desktop::credentials::DesktopProtocol;
    let protocol = DesktopProtocol::Rdp;
    let detection_host = state.remote_detection_host();
    let timeout = std::time::Duration::from_secs(u64::from(
        timeout_seconds.clamp(5, 120),
    ));
    let open_desktop = legacy && state.server_detection.show(
        ui,
        &detection_host,
        protocol,
        timeout,
        config_path,
        palette,
    );
    if let Some((port, loopback)) =
        state.server_detection.take_started_xrdp(&detection_host)
    {
        *action = state.open_saved_desktop(protocol, Some((port, loopback)));
    } else if open_desktop {
        *action = state.open_saved_desktop(protocol, None);
    }
    let mut notices = Vec::new();
    if let Some((port, verified_tunnel)) = state
        .server_detection
        .take_action_port_update(&detection_host, protocol)
    {
        let profile = state.rdp.get_or_insert_with(Default::default);
        if verified_tunnel {
            profile.tunnel_via_ssh = true;
        }
        profile.port = port;
        profile.port_auto = true;
        profile.port_manual = Some(false);
        notices.push(if verified_tunnel {
            format!("SSH tunnel enabled on verified RDP port {port}.")
        } else {
            format!("Port {port} applied from the post-action scan.")
        });
    }
    let configured_port =
        state.rdp.as_ref().map_or(3389, |profile| profile.port);
    if let Some(port) = state.server_detection.suggested_port(
        &detection_host,
        protocol,
        configured_port,
    ) {
        notices
            .push(format!("Detected RDP listener on port {port}."));
        let automatic = state.rdp.as_ref().is_none_or(|profile| {
            profile.port_manual != Some(true) && profile.gateway.trim().is_empty()
        });
        let use_response = !automatic && ui.button(format!("Use {port}")).clicked();
        if automatic || use_response {
            let profile =
                state.rdp.get_or_insert_with(Default::default);
            profile.port = port;
            profile.port_auto = true;
            profile.port_manual = Some(false);
            let updated_host = state.remote_detection_host();
            state.server_detection.retain_scan_after_port_edit(
                &detection_host, &updated_host, protocol,
            );
        }
    }

    kit::strip_card(ui, palette, |ui| {
        ui.horizontal(|ui| {
            if legacy {
            state.server_detection.show_strip(
                ui,
                &detection_host,
                protocol,
                timeout,
                palette,
            );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                crate::remote_desktop::editor::rdp_enable_switch(ui, &mut state.rdp, desktop_defaults, palette);
            });
        });
        if detection_host.host.trim().is_empty()
            || detection_host.user.trim().is_empty()
        {
            kit::hint(ui, palette, "Enter the SSH host and username to scan.");
        }
        for notice in &notices { kit::status_line(ui, palette, notice); }
    });

    ui.add_space(12.0);
    kit::card(
        ui,
        palette,
        crate::lucide::SHIELD,
        "Connection & security",
        |ui| {
            crate::remote_desktop::editor::rdp_connection(
                ui,
                &mut state.rdp,
                desktop_defaults,
                palette,
            );
        },
    );

    ui.add_space(12.0);
    kit::card(
        ui,
        palette,
        crate::lucide::LOCK,
        "Credentials",
        |ui| {
            crate::remote_desktop::editor::rdp_credentials(
                ui,
                &mut state.rdp,
                &mut state.rdp_password,
                palette,
            );
            #[cfg(target_os = "linux")]
            if !legacy {
                if let Some(saved) = state.saved_host.as_ref() {
                    if saved.rdp.as_ref().is_some_and(|p| p.credential_ref.is_some()) && kit::compact_button(ui, "View saved password", palette).clicked() {
                        *action = ModalAction::RevealSavedPassword(saved.id.clone(), Some(protocol));
                    }
                }
                return;
            }
            ui.add_space(12.0);
            let request = if state
                .rdp
                .as_ref()
                .is_some_and(|profile| profile.enabled)
            {
                let (port, security, tunnel_via_ssh, gateway) = {
                    let profile = state.rdp.as_ref().unwrap();
                    (
                        profile.port,
                        profile.security,
                        profile.tunnel_via_ssh,
                        (!profile.gateway.trim().is_empty())
                            .then(|| profile.gateway.clone()),
                    )
                };
                if state.host.trim().is_empty() || port == 0 {
                    None
                } else {
                    let mut ssh_host = state.remote_detection_host();
                    ssh_host.password.clear();
                    Some(crate::remote_desktop::probe::ProbeRequest {
                        host: state
                            .host
                            .trim()
                            .trim_matches(['[', ']'])
                            .into(),
                        port,
                        protocol,
                        rdp_security: security,
                        ssh_host: Some(ssh_host),
                        tunnel_via_ssh,
                        gateway,
                        config_path: Some(config_path.to_owned()),
                    })
                }
            } else {
                None
            };
            state.rdp_probe.show(
                ui,
                request,
                "Enter the host and port first.",
                timeout,
                palette,
            );
        },
    );

    ui.add_space(12.0);
    kit::card(
        ui,
        palette,
        crate::lucide::MONITOR,
        "Display & performance",
        |ui| {
            crate::remote_desktop::editor::rdp_display(
                ui,
                &mut state.rdp,
                desktop_defaults,
                palette,
            );
        },
    );

    ui.add_space(12.0);
    kit::card(
        ui,
        palette,
        crate::lucide::KEYBOARD,
        "Input & sharing",
        |ui| {
            crate::remote_desktop::editor::rdp_input(
                ui,
                &mut state.rdp,
                palette,
            );
        },
    );

    ui.add_space(12.0);
    kit::card(
        ui,
        palette,
        crate::lucide::FOLDER,
        "Devices & session",
        |ui| {
            crate::remote_desktop::editor::rdp_devices(
                ui,
                &mut state.rdp,
                palette,
            );
        },
    );
}
