fn render_ssh_host_vnc_tab(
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
    let protocol = DesktopProtocol::Vnc;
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
    if open_desktop {
        *action = state.open_saved_desktop(protocol, None);
    }
    let mut notices = Vec::new();
    if let Some((port, verified_tunnel)) = state
        .server_detection
        .take_action_port_update(&detection_host, protocol)
    {
        state.vnc_port_text = port.to_string();
        let profile =
            state.vnc.get_or_insert_with(Default::default);
        if verified_tunnel {
            profile.tunnel_via_ssh = true;
        }
        profile.port = port;
        profile.port_auto = true;
        profile.port_manual = Some(false);
        notices.push(if verified_tunnel {
            format!("SSH tunnel enabled on verified VNC port {port}.")
        } else {
            format!("Port {port} applied from the post-action scan.")
        });
    }
    let configured_port =
        state.vnc.as_ref().map_or(DEFAULT_VNC_PORT, |profile| profile.port);
    let displays =
        state.server_detection.vnc_displays(&detection_host);
    if displays.len() > 1 {
        notices.push("Detected displays:".to_owned());
        for display in &displays {
            let label = format!(
                "{} → {}{}",
                display.display,
                display.port,
                display.user.as_deref().map_or(
                    String::new(),
                    |user| format!(" · {user}")
                )
            );
            let display_response = ui.selectable_label(
                configured_port == display.port,
                label,
            );
            kit::focus_ring(
                ui,
                palette,
                &display_response,
                display_response.rect,
                10.0,
            );
            if display_response.clicked() {
                state.vnc_port_text = display.port.to_string();
                let profile =
                    state.vnc.get_or_insert_with(Default::default);
                profile.port = display.port;
                profile.port_auto = true;
                profile.port_manual = Some(false);
            }
        }
    } else if let Some(port) = state.server_detection.suggested_port(
        &detection_host,
        protocol,
        configured_port,
    ) {
        notices
            .push(format!("Detected VNC listener on port {port}."));
        let automatic = state.vnc.as_ref().is_none_or(|profile| {
            profile.port_manual != Some(true)
        });
        let use_response = !automatic && ui.button(format!("Use {port}")).clicked();
        if automatic || use_response {
            state.vnc_port_text = port.to_string();
            let profile =
                state.vnc.get_or_insert_with(Default::default);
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
            state.server_detection.show_strip(ui, &detection_host, protocol, timeout, palette);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                crate::remote_desktop::editor::vnc_enable_switch(ui, &mut state.vnc, &state.host, desktop_defaults, palette);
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
        crate::lucide::PLUG,
        "Connection",
        |ui| {
            crate::remote_desktop::editor::vnc_connection(
                ui,
                &mut state.vnc,
                &mut state.vnc_port_text,
                &state.host,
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
            crate::remote_desktop::editor::vnc_credentials(
                ui,
                &mut state.vnc,
                &mut state.vnc_password,
                palette,
            );
            #[cfg(target_os = "linux")]
            if !legacy {
                if let Some(saved) = state.saved_host.as_ref() {
                    if saved.vnc.as_ref().is_some_and(|p| p.credential_ref.is_some()) && kit::compact_button(ui, "View saved password", palette).clicked() {
                        *action = ModalAction::RevealSavedPassword(saved.id.clone(), Some(protocol));
                    }
                }
                return;
            }
            ui.add_space(12.0);
            let tunnel_via_ssh = if let Some(profile) = state
                .vnc
                .as_ref()
                .filter(|profile| profile.enabled)
            {
                Some(profile.tunnel_via_ssh)
            } else {
                None
            };
            let request = tunnel_via_ssh.and_then(|tunnel_via_ssh| {
                crate::remote_desktop::editor::vnc_port(
                    &state.vnc_port_text,
                    &state.host,
                )
                .filter(|_| !state.host.trim().is_empty())
                .map(|port| {
                    let mut ssh_host =
                        state.remote_detection_host();
                    ssh_host.password.clear();
                    crate::remote_desktop::probe::ProbeRequest {
                        host: state
                            .host
                            .trim()
                            .trim_matches(['[', ']'])
                            .into(),
                        port,
                        protocol,
                        rdp_security: Default::default(),
                        ssh_host: Some(ssh_host),
                        tunnel_via_ssh,
                        gateway: None,
                        config_path: Some(config_path.to_owned()),
                    }
                })
            });
            state.vnc_probe.show(
                ui,
                request,
                "Enter the host and a valid port or display first.",
                timeout,
                palette,
            );
        },
    );

    ui.add_space(12.0);
    kit::card(
        ui,
        palette,
        crate::lucide::ACTIVITY,
        "Display & clipboard",
        |ui| {
            crate::remote_desktop::editor::vnc_display(
                ui,
                &mut state.vnc,
                desktop_defaults,
                palette,
            );
        },
    );

    ui.add_space(12.0);
    kit::card(
        ui,
        palette,
        crate::lucide::SPARKLES,
        "Behavior",
        |ui| {
            crate::remote_desktop::editor::vnc_behavior(
                ui,
                &mut state.vnc,
                palette,
            );
        },
    );

    ui.add_space(12.0);
    kit::collapsible_card(
        ui,
        palette,
        crate::lucide::SLIDERS,
        "Advanced",
        &mut state.vnc_advanced_open,
        |ui| {
            crate::remote_desktop::editor::vnc_advanced(
                ui,
                &mut state.vnc,
                palette,
            );
        },
    );

    ui.add_space(12.0);
    kit::collapsible_card(
        ui,
        palette,
        crate::lucide::INFO,
        "Notes",
        &mut state.vnc_notes_open,
        |ui| {
            crate::remote_desktop::editor::vnc_notes(
                ui,
                palette,
            );
        },
    );
}
