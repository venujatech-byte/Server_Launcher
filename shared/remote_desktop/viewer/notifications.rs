impl Viewer {
    fn show_viewer_notices(&mut self, ctx: &egui::Context) {
        if let Some((shown, label)) = self.connection_error_notice.clone() {
            let remaining = Duration::from_secs(8).saturating_sub(shown.elapsed());
            if !remaining.is_zero() {
                let mut dismiss = false;
                egui::Area::new(egui::Id::new("remote_connection_error"))
                    .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, 42.0))
                    .order(egui::Order::Foreground)
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style())
                            .fill(egui::Color32::from_rgb(75, 25, 28))
                            .show(ui, |ui| {
                                ui.set_max_width(380.0);
                                ui.horizontal(|ui| {
                                    ui.label(toolbar_icon_text(crate::lucide::ALERT_TRIANGLE));
                                    ui.label(label);
                                    dismiss = ui
                                        .small_button(toolbar_icon_text(crate::lucide::X))
                                        .clicked();
                                });
                            });
                    });
                if dismiss {
                    self.connection_error_notice = None;
                } else {
                    ctx.request_repaint_after(remaining);
                }
            } else {
                self.connection_error_notice = None;
            }
        }
        if let Some((shown, label)) = self.clipboard_notice.clone() {
            let remaining = Duration::from_secs(2).saturating_sub(shown.elapsed());
            if !remaining.is_zero() {
                egui::Area::new(egui::Id::new("clipboard_activity"))
                    .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, 92.0))
                    .order(egui::Order::Foreground)
                    .interactable(false)
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(label));
                    });
                ctx.request_repaint_after(remaining);
            } else {
                self.clipboard_notice = None;
            }
        }
    }
}
