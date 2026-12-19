// Compact panel content shared by the Settings tabs, not the tab bar.
fn panel_title(ui: &mut Ui, palette: &crate::theme::ThemePalette, title: &str) {
    ui.label(
        RichText::new(title)
            .size(14.0)
            .strong()
            .color(palette.text_primary),
    );
}

fn panel_help(ui: &mut Ui, palette: &crate::theme::ThemePalette, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(11.0).color(palette.text_muted)).wrap());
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
    if width < 360.0 {
        labels(ui);
        control(ui);
    } else {
        ui.horizontal(|ui| {
            let control_width = 156.0_f32.min(width * 0.42);
            let label_width = width - control_width - ui.spacing().item_spacing.x;
            ui.allocate_ui_with_layout(
                egui::vec2(label_width, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(label_width);
                    labels(ui);
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(control_width, 28.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_width(control_width);
                    ui.spacing_mut().combo_width = control_width;
                    ui.spacing_mut().slider_width = 88.0;
                    control(ui);
                },
            );
        });
    }
}
