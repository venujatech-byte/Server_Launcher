pub(crate) fn rdp_input(
    ui: &mut Ui,
    draft: &mut Option<RdpProfile>,
    palette: &ThemePalette,
) {
    let mut profile = draft.clone().unwrap_or_default();
    ui.add_enabled_ui(profile.enabled, |ui| {
        let mut layout = profile.keyboard_layout;
        kit::two_fields(
            ui,
            |ui| {
                kit::select_field(
                    ui,
                    palette,
                    "Keyboard layout",
                    &mut layout,
                    &[
                        (None, "Auto"),
                        (Some(0x0409), "English (US)"),
                        (Some(0x0809), "English (UK)"),
                        (Some(0x0407), "German"),
                        (Some(0x040c), "French"),
                    ],
                    None,
                )
            },
            |ui| {
                kit::select_field(
                    ui,
                    palette,
                    "Clipboard",
                    &mut profile.clipboard,
                    clipboard_items(),
                    None,
                )
            },
        );
        profile.keyboard_layout = layout;
        if profile.gateway.trim().is_empty() && profile.clipboard != Clipboard::Off {
            ui.horizontal(|ui| {
                let mut use_x11 = profile.clipboard_x11_display.is_some();
                if ui.checkbox(&mut use_x11, "Use X11 over SSH for clipboard images").changed() {
                    profile.clipboard_x11_display = use_x11.then_some(10);
                }
                if let Some(display) = &mut profile.clipboard_x11_display {
                    ui.add(egui::DragValue::new(display).range(0..=999).prefix(":"))
                        .on_hover_text("Use the display number from echo $DISPLAY inside this xrdp session. Requires xclip and the same SSH user.");
                }
            });
        }

        ui.add_space(12.0);
        kit::two_fields(
            ui,
            |ui| {
                kit::select_field(
                    ui,
                    palette,
                    "Audio output",
                    &mut profile.audio,
                    &[
                        (Audio::Local, "Play locally (RDP)"),
                        (Audio::Ssh, "Play locally (SSH, Linux host)"),
                        (Audio::Off, "Off"),
                    ],
                    None,
                )
            },
            |ui| {
                ui.add_space(25.5);
                kit::switch(
                    ui,
                    &mut profile.mic,
                    "Share microphone",
                    None,
                    palette,
                )
            },
        );

        ui.add_space(12.0);
        kit::section(ui, palette, "Input options", |ui| {
            ui.add_space(4.0);
            kit::two_fields(
                ui,
                |ui| {
                    kit::switch(
                        ui,
                        &mut profile.view_only,
                        "Start in view-only mode",
                        None,
                        palette,
                    )
                },
                |ui| {
                    kit::switch(
                        ui,
                        &mut profile.left_handed_mouse,
                        "Left-handed mouse support",
                        None,
                        palette,
                    )
                },
            );
            ui.add_space(10.0);
            kit::switch(
                ui,
                &mut profile.disable_smooth_scrolling,
                "Disable smooth scrolling",
                None,
                palette,
            );
        });
    });
    if draft.is_some() || profile.enabled {
        *draft = Some(profile);
    }
}
