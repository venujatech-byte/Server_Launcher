// Compact panel content shared by the Settings tabs, not the tab bar.
fn panel_title(ui: &mut Ui, palette: &crate::theme::ThemePalette, title: &str) {
    ui.label(
        RichText::new(title)
            .size(13.0)
            .strong()
            .color(palette.text_primary),
    );
}

fn panel_help(ui: &mut Ui, palette: &crate::theme::ThemePalette, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(10.5).color(palette.text_muted)).wrap());
}

fn panel_control(
    ui: &mut Ui,
    palette: &crate::theme::ThemePalette,
    label: &str,
    help: Option<&str>,
    control: impl FnOnce(&mut Ui),
) {
    let labels = |ui: &mut Ui| {
        ui.label(RichText::new(label).size(11.5).color(palette.text_primary));
        if let Some(help) = help {
            panel_help(ui, palette, help);
        }
    };
    let width = ui.available_width();
    if width < 400.0 {
        labels(ui);
        control(ui);
    } else {
        ui.horizontal_top(|ui| {
            let label_width = width * 0.55;
            ui.allocate_ui_with_layout(
                egui::vec2(label_width, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(label_width);
                    ui.add_space(3.0);
                    labels(ui);
                },
            );
            ui.vertical(control);
        });
    }
}
