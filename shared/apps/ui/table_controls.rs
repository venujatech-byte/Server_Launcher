const ROW_HEIGHT: f32 = 30.0;

fn source_badge_colors(source: AppSource, p: &ThemePalette) -> (Color32, Color32) {
    match source {
        AppSource::Flatpak => (p.bg_button, p.info),
        AppSource::Desktop | AppSource::Appx => (p.bg_button, p.accent),
        AppSource::ChromePwa => (p.bg_button, p.success),
        _ => (p.bg_button, p.text_muted),
    }
}

fn ghost_button(ui: &mut Ui, label: impl Into<String>, color: Color32, p: &ThemePalette, enabled: bool) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label.into()).size(11.5).color(color))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(6.0));
    let prev_hover = ui.visuals().widgets.hovered.weak_bg_fill;
    ui.visuals_mut().widgets.hovered.weak_bg_fill = p.bg_button_hover;
    let resp = ui.add_enabled(enabled, btn);
    ui.visuals_mut().widgets.hovered.weak_bg_fill = prev_hover;
    resp
}

fn cell_ui(ui: &mut Ui, width: f32, height: f32, align_right: bool, add_contents: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let layout = if align_right {
        egui::Layout::right_to_left(egui::Align::Center)
    } else {
        egui::Layout::left_to_right(egui::Align::Center)
    };
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    add_contents(&mut child);
}

fn sort_header(
    state: &mut AppsManagerState,
    ui: &mut Ui,
    p: &ThemePalette,
    label: &str,
    col: AppSortCol,
    width: f32,
) {
    let active = state.sort_col == col;
    let arrow = if active {
        if state.sort_desc { " ↓" } else { " ↑" }
    } else {
        ""
    };
    cell_ui(ui, width, 22.0, false, |ui| {
        let btn = egui::Button::new(
            RichText::new(format!("{}{}", label, arrow))
                .size(11.0)
                .strong()
                .color(if active { p.accent } else { p.text_muted }),
        )
        .frame(false);
        if ui.add(btn).clicked() {
            if state.sort_col == col {
                state.sort_desc = !state.sort_desc;
            } else {
                state.sort_col = col;
                state.sort_desc = matches!(col, AppSortCol::Size | AppSortCol::InstalledDate);
            }
            state.mark_filter_dirty();
        }
    });
}

fn meta_row(ui: &mut Ui, p: &ThemePalette, label_w: f32, val_w: f32, label: &str, value: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(label_w, 18.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.label(RichText::new(label).size(12.0).color(p.text_muted));
        },
    );
    ui.allocate_ui_with_layout(
        egui::vec2(val_w, 18.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.add(egui::Label::new(RichText::new(value).size(12.5).color(p.text_primary)).truncate())
                .hover_tip(value);
        },
    );
    ui.end_row();
}
