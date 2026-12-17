fn settings_shortcuts(ui: &mut Ui, palette: &crate::theme::ThemePalette) {
    settings_card(ui, palette, |ui| {
        panel_title(
            ui,
            palette,
            &format!("{} Keyboard shortcuts", crate::lucide::KEYBOARD),
        );
        panel_help(ui, palette, "Shortcuts for navigation and server controls.");

        let shortcuts = [
            ("Ctrl+P / Ctrl+K", "Quick Launch & Command Palette"),
            ("Ctrl+,", "Open Settings & Preferences"),
            ("Ctrl+A", "Start All Servers"),
            ("Ctrl+X", "Stop All Servers"),
            ("Ctrl+F", "Focus Instance Search Bar"),
            ("Esc", "Close Modals / Dismiss Dialogs"),
        ];

        for (keys, description) in shortcuts {
            let keycap = |ui: &mut Ui| {
                Frame::none()
                    .fill(palette.bg_input)
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                    .show(ui, |ui| {
                        ui.set_min_width(106.0);
                        ui.label(
                            RichText::new(keys)
                                .size(10.5)
                                .monospace()
                                .strong()
                                .color(palette.accent),
                        );
                    });
            };
            let describe = |ui: &mut Ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(description)
                            .size(11.5)
                            .color(palette.text_secondary),
                    )
                    .wrap(),
                );
            };
            if ui.available_width() < 245.0 {
                keycap(ui);
                describe(ui);
            } else {
                ui.horizontal_top(|ui| {
                    keycap(ui);
                    describe(ui);
                });
            }
        }
    });
}
