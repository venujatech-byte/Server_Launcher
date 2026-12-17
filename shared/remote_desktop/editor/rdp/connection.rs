pub(crate) fn rdp_connection(
    ui: &mut Ui,
    draft: &mut Option<RdpProfile>,
    defaults: &crate::config::RemoteDesktopSettings,
    palette: &ThemePalette,
) {
    let mut profile = draft.clone().unwrap_or_else(|| new_rdp_profile(defaults));
    ui.add_enabled_ui(profile.enabled, |ui| {
        kit::two_fields(
            ui,
            |ui| {
                let response = kit::drag_field(
                    ui,
                    palette,
                    "Port",
                    &mut profile.port,
                    1..=u16::MAX,
                    "",
                    true,
                    profile.port_auto.then_some("auto"),
                );
                if response.changed() {
                    profile.port_auto = false;
                    profile.port_manual = Some(true);
                }
            },
            |ui| {
                kit::select_field(
                    ui,
                    palette,
                    "Security",
                    &mut profile.security,
                    &[
                        (RdpSecurity::Auto, "Auto (NLA or TLS)"),
                        (RdpSecurity::Nla, "NLA"),
                        (RdpSecurity::Tls, "TLS"),
                    ],
                    Some("Auto negotiates NLA or TLS. Unencrypted legacy RDP is disabled."),
                );
            },
        );

        kit::field_label(ui, "RD Gateway host", false, palette);
        kit::text_field(ui, &mut profile.gateway, "Optional", false, palette);
        kit::hint(
            ui,
            palette,
            "Uses the RDP username and password for gateway sign-in. Gateway TLS certificates must be system-trusted.",
        );

        kit::two_fields(
            ui,
            |ui| {
                ui.add_enabled_ui(profile.gateway.trim().is_empty(), |ui| {
                    kit::switch(
                        ui,
                        &mut profile.tunnel_via_ssh,
                        "Tunnel via SSH",
                        None,
                        palette,
                    )
                })
            },
            |ui| {
                kit::switch(
                    ui,
                    &mut profile.auto_reconnect,
                    "Auto-reconnect",
                    None,
                    palette,
                )
            },
        );

        if !profile.gateway.trim().is_empty() && profile.tunnel_via_ssh {
            ui.add_space(10.0);
            kit::status_line(
                ui,
                palette,
                "RD Gateway and SSH tunneling cannot be combined. Disable the saved SSH tunnel to connect.",
            );
            if kit::compact_button(ui, "Disable SSH tunnel", palette).clicked() {
                profile.tunnel_via_ssh = false;
            }
        } else if !profile.gateway.trim().is_empty() {
            ui.add_space(10.0);
            kit::status_line(
                ui,
                palette,
                "RD Gateway provides the network tunnel; SSH tunneling is not needed.",
            );
        }
    });
    if draft.is_some() || profile.enabled {
        *draft = Some(profile);
    }
}
