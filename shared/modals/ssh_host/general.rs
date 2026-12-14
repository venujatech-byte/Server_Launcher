fn render_ssh_host_general_tab(
    ui: &mut egui::Ui,
    state: &mut SshHostModalState,
    palette: &ThemePalette,
) {
    kit::strip_card(ui, palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Auto-detect from ~/.ssh/config")
                    .size(11.0)
                    .color(palette.text_primary),
            );
            ui.with_layout(
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    if kit::compact_button(
                        ui,
                        RichText::new("Scan Hosts").size(11.0),
                        palette,
                    )
                    .clicked()
                    {
                        let imported =
                            crate::remote::import_from_ssh_config();
                        if let Some(first) = imported.first() {
                            state.name = first.name.clone();
                            state.host = first.host.clone();
                            state.port_str = first.port.to_string();
                            state.user = first.user.clone();
                            state.key_path = first.key_path.clone();
                            state.test_result = Some(Ok(format!(
                                "Detected '{}' ({} hosts in ~/.ssh/config)",
                                first.name,
                                imported.len()
                            )));
                        } else {
                            state.test_result = Some(Err(
                                "No hosts found in ~/.ssh/config"
                                    .to_string(),
                            ));
                        }
                    }
                },
            );
        });
    });

    ui.add_space(12.0);
    kit::card(
        ui,
        palette,
        crate::lucide::SERVER,
        "Host details",
        |ui| {
            kit::field_label(ui, "Display Name", true, palette);
            kit::text_field(
                ui,
                &mut state.name,
                "e.g. Dev Cloud Server, Staging VPS",
                false,
                palette,
            );
            ui.add_space(12.0);
            kit::two_fields(
                ui,
                |ui| {
                    kit::field_label(
                        ui,
                        "Host / IP Address",
                        true,
                        palette,
                    );
                    kit::text_field(
                        ui,
                        &mut state.host,
                        "192.168.1.100 or vps.example.com",
                        false,
                        palette,
                    )
                },
                |ui| {
                    kit::field_label(ui, "Port", false, palette);
                    kit::text_field(
                        ui,
                        &mut state.port_str,
                        "22",
                        false,
                        palette,
                    )
                },
            );
            ui.add_space(12.0);
            // Non-obvious: this optional label was 11.5
            // before the restyle, unlike the 12px field labels.
            ui.label(
                RichText::new("Default Remote Directory (optional)")
                    .size(11.5)
                    .color(palette.text_secondary),
            );
            kit::text_field(
                ui,
                &mut state.remote_cwd,
                "/var/www or /home/ubuntu/app",
                false,
                palette,
            );
        },
    );
}
