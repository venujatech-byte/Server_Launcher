// ─────────────────────────────────────────────────────────────────────────────
// Helper rendering functions for crisp UI elements
// ─────────────────────────────────────────────────────────────────────────────

fn draw_status_dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 6.0, color.gamma_multiply(0.25));
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

#[allow(dead_code)]
fn render_m3_status_chip(ui: &mut Ui, label: &str, dot_color: Color32, container_color: Color32, text_color: Color32) {
    Frame::none()
        .fill(container_color)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(999.0))
        .inner_margin(egui::Margin::symmetric(10.0, 3.5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (rect, _) = ui.allocate_exact_size(egui::vec2(7.0, 7.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 3.5, dot_color);
                ui.label(
                    RichText::new(label)
                        .size(11.0)
                        .strong()
                        .color(text_color),
                );
            });
        });
}

#[allow(dead_code)]
fn render_group_badge(ui: &mut Ui, text: &str) {
    let visuals = ui.visuals();
    let bg = visuals.faint_bg_color;
    let text_col = visuals.selection.bg_fill;
    Frame::none()
        .fill(bg)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(999.0))
        .inner_margin(egui::Margin::symmetric(8.0, 2.5))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .size(10.5)
                    .color(text_col)
                    .strong(),
            );
        });
}

pub fn render_app_logo(ui: &mut Ui, size: f32) -> egui::Response {
    let small = size * ui.ctx().pixels_per_point() <= 48.0;
    let id = egui::Id::new(("launcher-brand", small));
    // The startup gate and launcher have separate egui texture managers.
    let cached = ui.ctx().data(|data| data.get_temp::<egui::TextureHandle>(id));
    let texture = cached.unwrap_or_else(|| {
        let bytes: &[u8] = if small {
            include_bytes!("../../../assets/server-launcher-icons/linux/hicolor/48x48/apps/server-launcher.png")
        } else {
            include_bytes!("../../../assets/icon_96.png")
        };
        let rgba = image::load_from_memory(bytes).expect("bundled launcher logo").into_rgba8();
        let dimensions = [rgba.width() as usize, rgba.height() as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(dimensions, &rgba);
        let texture = ui.ctx().load_texture("launcher-brand", image, egui::TextureOptions::LINEAR);
        ui.ctx().data_mut(|data| data.insert_temp(id, texture.clone()));
        texture
    });
    ui.image((texture.id(), egui::Vec2::splat(size)))
}

#[allow(dead_code)]
fn render_metric_pill(ui: &mut Ui, icon: &str, label: &str, text_color: Color32) {
    let bg_color = ui.visuals().widgets.inactive.bg_fill;
    render_metric_pill_custom(ui, icon, label, text_color, bg_color);
}

#[allow(dead_code)]
fn render_metric_pill_custom(ui: &mut Ui, icon: &str, label: &str, text_color: Color32, bg_color: Color32) {
    Frame::none()
        .fill(bg_color)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(999.0))
        .inner_margin(egui::Margin::symmetric(8.0, 3.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if !icon.is_empty() {
                    ui.label(RichText::new(icon).size(10.5));
                }
                ui.label(RichText::new(label).size(11.0).monospace().color(text_color).strong());
            });
        });
}
