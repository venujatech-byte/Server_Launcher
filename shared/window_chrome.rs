use eframe::glow::HasContext as _;

pub(crate) fn round_corners(ctx: &egui::Context) {
    let flush_edges = ctx.input(|input| {
        let viewport = input.viewport();
        viewport.maximized == Some(true) || viewport.fullscreen == Some(true)
    });
    if flush_edges {
        return;
    }
    let rect = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Debug,
        egui::Id::new("window-corner-mask"),
    ));
    painter.add(egui::PaintCallback {
        rect,
        callback: std::sync::Arc::new(eframe::egui_glow::CallbackFn::new(|info, painter| {
            let [width, height] = info.screen_size_px.map(|length| length as i32);
            let radius = (11.0 * info.pixels_per_point).round() as i32;
            let radius = radius.min(width / 2).min(height / 2);

            // Custom decorations already paint to the viewport edges. Clear the
            // pixels outside each corner arc on the transparent native surface.
            let gl = painter.gl();
            unsafe {
                gl.enable(eframe::glow::SCISSOR_TEST);
                gl.clear_color(0.0, 0.0, 0.0, 0.0);
                for row in 0..radius {
                    let y = (radius - row) as f32 - 0.5;
                    let cut =
                        (radius as f32 - ((radius * radius) as f32 - y * y).sqrt()).round() as i32;
                    if cut > 0 {
                        for x in [0, width - cut] {
                            for y in [row, height - 1 - row] {
                                gl.scissor(x, y, cut, 1);
                                gl.clear(eframe::glow::COLOR_BUFFER_BIT);
                            }
                        }
                    }
                }
            }
        })),
    });
}
