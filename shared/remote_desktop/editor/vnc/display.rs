pub(crate) fn vnc_display(
    ui: &mut Ui,
    draft: &mut Option<VncProfile>,
    defaults: &crate::config::RemoteDesktopSettings,
    palette: &ThemePalette,
) {
    let mut profile = draft
        .clone()
        .unwrap_or_else(|| new_vnc_profile("", defaults));
    ui.add_enabled_ui(profile.enabled, |ui| {
        kit::two_fields(
            ui,
            |ui| {
                kit::select_field(
                    ui,
                    palette,
                    "Quality",
                    &mut profile.quality,
                    quality_items(),
                    None,
                )
            },
            |ui| {
                kit::select_field(
                    ui,
                    palette,
                    "Color depth",
                    &mut profile.color_depth,
                    color_depth_items(),
                    None,
                )
            },
        );
        ui.add_space(12.0);
        kit::two_fields(
            ui,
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
            |ui| {
                kit::select_field(
                    ui,
                    palette,
                    "Scaling",
                    &mut profile.scaling,
                    scaling_items(),
                    None,
                )
            },
        );
        if profile.clipboard != Clipboard::Off {
            ui.horizontal(|ui| {
                let mut custom = profile.clipboard_x11_display.is_some();
                if ui.checkbox(&mut custom, "Custom X11 display for clipboard").changed() {
                    profile.clipboard_x11_display = custom.then(|| profile.clipboard_display().unwrap_or(0));
                }
                if let Some(display) = &mut profile.clipboard_x11_display {
                    ui.add(egui::DragValue::new(display).range(0..=999).prefix(":"))
                        .on_hover_text("Use the display number from echo $DISPLAY in the VNC desktop. Requires xclip and SSH access as the desktop user.");
                }
            });
        }
    });
    if draft.is_some() || profile.enabled {
        *draft = Some(profile);
    }
}
