pub(crate) fn vnc_credentials(
    ui: &mut Ui,
    draft: &mut Option<VncProfile>,
    password: &mut PasswordDraft,
    palette: &ThemePalette,
) {
    let mut profile = draft.clone().unwrap_or_default();
    if profile.enabled {
        password.show(ui, &mut profile.credential_ref, palette);
        ui.add_space(12.0);
        if profile.username.trim().is_empty() {
            kit::status_line(ui, palette, "Classic VNC passwords are limited to eight bytes.");
        } else if !profile.tunnel_via_ssh {
            ui.label(
                egui::RichText::new(
                    "Enable Tunnel via SSH before using username/password authentication.",
                )
                .size(12.0)
                .color(palette.danger),
            );
        }
    }
    if draft.is_some() || profile.enabled {
        *draft = Some(profile);
    }
}
