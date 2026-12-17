pub(crate) fn vnc_behavior(ui: &mut Ui, draft: &mut Option<VncProfile>, palette: &ThemePalette) {
    let mut profile = draft.clone().unwrap_or_default();
    ui.add_enabled_ui(profile.enabled, |ui| {
        kit::two_fields(
            ui,
            |ui| kit::switch(ui, &mut profile.view_only, "View only", None, palette),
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
        ui.add_space(10.0);
        kit::two_fields(
            ui,
            |ui| kit::switch(ui, &mut profile.shared, "Shared session", None, palette),
            |ui| {
                kit::switch(
                    ui,
                    &mut profile.close_on_failure,
                    "Close on connection failure",
                    None,
                    palette,
                )
            },
        );
        ui.add_space(10.0);
        kit::two_fields(
            ui,
            |ui| {
                kit::switch(
                    ui,
                    &mut profile.show_remote_cursor,
                    "Show remote cursor",
                    None,
                    palette,
                )
            },
            |ui| {
                kit::switch(
                    ui,
                    &mut profile.disable_smooth_scrolling,
                    "Disable smooth scrolling",
                    None,
                    palette,
                )
            },
        );
    });
    if draft.is_some() || profile.enabled {
        *draft = Some(profile);
    }
}
