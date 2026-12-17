pub(crate) fn vnc_connection(
    ui: &mut Ui,
    draft: &mut Option<VncProfile>,
    port_text: &mut String,
    host: &str,
    defaults: &crate::config::RemoteDesktopSettings,
    palette: &ThemePalette,
) {
    let mut profile = draft
        .clone()
        .unwrap_or_else(|| new_vnc_profile(host, defaults));
    ui.add_enabled_ui(profile.enabled, |ui| {
        kit::two_fields(
            ui,
            |ui| {
                kit::field_label(ui, "Port or display", true, palette);
                if kit::text_field(ui, port_text, &DEFAULT_VNC_PORT.to_string(), false, palette).changed() {
                    profile.port_auto = false;
                    profile.port_manual = Some(true);
                }
                if profile.port_auto {
                    kit::hint(ui, palette, "Port assigned from the detected VNC display.");
                }
            },
            |ui| {
                kit::field_label(ui, "Username", false, palette);
                kit::text_field(ui, &mut profile.username, "Optional", false, palette);
                kit::hint(
                    ui,
                    palette,
                    &format!(
                        "{} Username/password auth requires VeNCrypt Plain through an SSH tunnel; direct plaintext auth is blocked.",
                        crate::lucide::SHIELD
                    ),
                );
            },
        );

        ui.add_space(12.0);
        kit::switch(
            ui,
            &mut profile.tunnel_via_ssh,
            "Tunnel via SSH",
            Some("The VNC connection is carried through this host's SSH connection."),
            palette,
        );
        if !profile.tunnel_via_ssh {
            ui.add_space(6.0);
            kit::status_line(
                ui,
                palette,
                "Classic VNC is unencrypted. Use an SSH tunnel on untrusted networks.",
            );
        }
        kit::switch(
            ui,
            &mut profile.playback_over_ssh,
            "Play remote audio over SSH",
            Some("Listen to the Linux SSH user?s default desktop output during this VNC session."), palette);
        if let Some(port) = vnc_port(port_text, host) {
            profile.port = port;
        }
    });
    if draft.is_some() || profile.enabled {
        *draft = Some(profile);
    }
}
