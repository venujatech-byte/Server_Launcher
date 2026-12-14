fn settings_shortcuts(ui: &mut Ui, palette: &crate::theme::ThemePalette) {
    // KEYBOARD SHORTCUTS MATRIX
    settings_card(ui, palette,
        |ui| {
            ui.label(RichText::new(format!("{} Keyboard shortcuts", crate::lucide::KEYBOARD)).size(13.0).strong().color(palette.text_primary));
            ui.add_space(4.0);
            ui.label(RichText::new("Shortcuts for navigation and server controls.").size(11.0).color(palette.text_muted));
            ui.add_space(12.0);

            let shortcuts = [
                ("Ctrl+P / Ctrl+K", "Quick Launch & Command Palette"),
                ("Ctrl+,", "Open Settings & Preferences"),
                ("Ctrl+A", "Start All Servers"),
                ("Ctrl+X", "Stop All Servers"),
                ("Ctrl+F", "Focus Instance Search Bar"),
                ("Esc", "Close Modals / Dismiss Dialogs"),
            ];

            for (keys, desc) in shortcuts {
                ui.horizontal_top(|ui| {
                    Frame::none()
                        .fill(palette.bg_input)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(6.0))
                        .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                        .show(ui, |ui| {
                            ui.set_width(110.0);
                            ui.label(RichText::new(keys).size(10.5).monospace().strong().color(palette.accent));
                        });
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(RichText::new(desc).size(11.5).color(palette.text_secondary)).wrap());
                });
                ui.add_space(3.0);
            }
        });
}
