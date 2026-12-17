pub(crate) fn vnc_advanced(ui: &mut Ui, draft: &mut Option<VncProfile>, palette: &ThemePalette) {
    let mut profile = draft.clone().unwrap_or_default();
    ui.add_enabled_ui(profile.enabled, |ui| {
        kit::hint(
            ui,
            palette,
            "Encoding priority (first supported encoding is preferred)",
        );
        for index in 0..profile.encodings.len() {
            let encoding = profile.encodings[index];
            let label = match encoding {
                Encoding::Tight => "Tight",
                Encoding::Zrle => "ZRLE",
                Encoding::CopyRect => "CopyRect",
                Encoding::Raw => "Raw",
            };
            let enabled = index > 0 && ui.is_enabled();
            let row_fill = if ui.is_enabled() {
                palette.bg_main
            } else {
                palette.bg_subtle
            };
            let move_up = ui
                .push_id(index, |ui| {
                    egui::Frame::none()
                        .fill(row_fill)
                        .rounding(egui::Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(12.0, 3.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [ui.available_width() - 100.0, 30.0],
                                    egui::Label::new(format!("{}. {}", index + 1, label)),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.add_enabled(
                                            index > 0,
                                            kit::compact_button_widget_enabled(palette, "Move up", enabled),
                                        )
                                        .clicked()
                                    },
                                )
                                .inner
                            })
                            .inner
                        })
                        .inner
                })
                .inner;
            if move_up {
                profile.encodings.swap(index, index - 1);
                break;
            }
        }

        ui.add_space(12.0);
        #[cfg(target_os = "linux")]
        kit::drag_field(
            ui,
            palette,
            "TCP user timeout (seconds)",
            &mut profile.tcp_user_timeout_secs,
            0..=2_147_483,
            "",
            false,
            None,
        );
        #[cfg(not(target_os = "linux"))]
        kit::status_line(
            ui,
            palette,
            "TCP user timeout is available for direct Linux connections only.",
        );
        #[cfg(target_os = "linux")]
        kit::hint(
            ui,
            palette,
            "0 uses the operating system default; this is not an idle timeout.",
        );
        #[cfg(target_os = "linux")]
        kit::status_line(
            ui,
            palette,
            "TCP user timeout only applies to direct connections, not SSH tunnels.",
        );
    });
    if draft.is_some() || profile.enabled {
        *draft = Some(profile);
    }
}
