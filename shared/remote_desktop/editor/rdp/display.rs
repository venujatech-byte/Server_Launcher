pub(crate) fn rdp_display(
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
                kit::select_field(
                    ui,
                    palette,
                    "Display painting",
                    &mut profile.painting,
                    &[
                        (RdpPainting::Smooth, "Smooth"),
                        (RdpPainting::Fast, "Fast / crisp"),
                    ],
                    Some("Smooth filtering blends scaled pixels; Fast uses sharper nearest-neighbor sampling."),
                )
            },
            |ui| {
                kit::select_field(
                    ui,
                    palette,
                    "Texture upload",
                    &mut profile.frame_painting,
                    &[
                        (RdpFramePainting::Incremental, "Changed regions (recommended)"),
                        (RdpFramePainting::FullFrame, "Full-frame compatibility mode"),
                    ],
                    Some("Full-frame mode uploads the complete local image after each update. It can use more CPU and memory; it does not change remote rendering, codec, or network behavior."),
                )
            },
        );

        ui.add_space(12.0);
        let selected = profile.color_profile.unwrap_or(RdpColorProfile::Automatic);
        let supported = [
            (RdpColorProfile::Automatic, "Automatic (32 bpp)"),
            (RdpColorProfile::GfxRfx, "GFX RFX (32 bpp)"),
            (RdpColorProfile::GfxRfxProgressive, "GFX RFX Progressive (32 bpp)"),
            (RdpColorProfile::GfxAvc444, "GFX AVC444 (32 bpp)"),
            (RdpColorProfile::GfxAvc420, "GFX AVC420 (32 bpp)"),
            (RdpColorProfile::RemoteFx, "RemoteFX (32 bpp)"),
            (RdpColorProfile::TrueColor32, "True color (32 bpp)"),
            (RdpColorProfile::TrueColor24, "True color (24 bpp)"),
            (RdpColorProfile::HighColor16, "High color (16 bpp)"),
            (RdpColorProfile::HighColor15, "High color (15 bpp)"),
            (RdpColorProfile::Color256, "256 colors (8 bpp)"),
        ];
        let items: Vec<(Option<RdpColorProfile>, &str)> = supported
            .iter()
            .map(|(profile, label)| (Some(*profile), *label))
            .collect();
        let mut value = Some(selected);
        kit::select_field(
            ui,
            palette,
            "Color profile",
            &mut value,
            &items,
            Some("AVC profiles require a Cisco OpenH264 library selected in Settings → Remote Desktop."),
        );
        profile.color_profile = value;
        kit::hint(
            ui,
            palette,
            "RemoteFX is advertised to the server; the server still chooses the negotiated codec.",
        );

        ui.add_space(12.0);
        kit::two_fields(
            ui,
            |ui| {
                kit::select_field(
                    ui,
                    palette,
                    "Initial scaling",
                    &mut profile.scaling,
                    scaling_items(),
                    None,
                )
            },
            |ui| {
                kit::select_field(
                    ui,
                    palette,
                    "Resolution",
                    &mut profile.resolution,
                    &[
                        (Resolution::FitWindow, "Fit window (dynamic)"),
                        (Resolution::Fixed, "Fixed size"),
                        (Resolution::MatchLocalScreen, "Match local screen"),
                    ],
                    None,
                )
            },
        );
        if profile.resolution == Resolution::Fixed {
            ui.add_space(10.0);
            kit::two_fields(
                ui,
                |ui| {
                    kit::drag_field(
                        ui,
                        palette,
                        "Width",
                        &mut profile.width,
                        1..=8192,
                        "",
                        false,
                        None,
                    )
                },
                |ui| {
                    kit::drag_field(
                        ui,
                        palette,
                        "Height",
                        &mut profile.height,
                        1..=8192,
                        "",
                        false,
                        None,
                    )
                },
            );
        }

        ui.add_space(12.0);
        kit::switch(
            ui,
            &mut profile.multi_monitor,
            "Two side-by-side remote monitors",
            Some("Uses the selected resolution as a combined display; server support is required."),
            palette,
        );
    });
    if draft.is_some() || profile.enabled {
        *draft = Some(profile);
    }
}
