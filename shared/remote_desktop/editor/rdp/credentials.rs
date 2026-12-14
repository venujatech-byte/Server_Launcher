pub(crate) fn rdp_credentials(
    ui: &mut Ui,
    draft: &mut Option<RdpProfile>,
    password: &mut PasswordDraft,
    palette: &ThemePalette,
) {
    let mut profile = draft.clone().unwrap_or_default();
    ui.add_enabled_ui(profile.enabled, |ui| {
        kit::switch(
            ui,
            &mut profile.same_username_as_ssh,
            "Same username as SSH",
            None,
            palette,
        );
        ui.add_space(12.0);
        kit::two_fields(
            ui,
            |ui| {
                kit::field_label(ui, "Username", true, palette);
                ui.add_enabled_ui(!profile.same_username_as_ssh, |ui| {
                    kit::text_field_with_disabled_style(
                        ui,
                        &mut profile.username,
                        "ubuntu",
                        false,
                        palette,
                        palette.bg_subtle,
                        palette.text_muted,
                    )
                })
            },
            |ui| {
                kit::field_label(ui, "Domain", false, palette);
                kit::text_field(ui, &mut profile.domain, "Optional", false, palette)
            },
        );
        if profile.enabled {
            ui.add_space(12.0);
            password.show(ui, &mut profile.credential_ref, palette);
        }
    });
    if draft.is_some() || profile.enabled {
        *draft = Some(profile);
    }
}
