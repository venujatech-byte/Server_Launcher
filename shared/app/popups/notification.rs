impl LauncherApp {
    fn show_launcher_notification(&mut self, ctx: &Context, p: &crate::theme::ThemePalette) {
        if self.import_status_msg.is_none() {
            if let Some((message, is_error)) = self.docker_page.take_lifecycle_notification() {
                self.import_status_msg = Some((message, is_error, Instant::now()));
            }
        }
        if let Some((message, is_error, shown_at)) = &self.import_status_msg {
            let remaining = Duration::from_secs(6).saturating_sub(shown_at.elapsed());
            if !*is_error && remaining.is_zero() {
                self.import_status_msg = None;
                ctx.request_repaint();
            } else {
                if !*is_error {
                    ctx.request_repaint_after(remaining);
                }
                let width = (ctx.screen_rect().width() - 52.0).clamp(120.0, 330.0);
                let dismissed = egui::Area::new(egui::Id::new("launcher_notification"))
                    .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-14.0, 82.0))
                    .order(egui::Order::Foreground)
                    .movable(false)
                    .show(ctx, |ui| {
                        *ui.visuals_mut() = p.egui_visuals();
                        Frame::popup(ui.style())
                            .fill(p.bg_card)
                            .inner_margin(egui::Margin::same(12.0))
                            .show(ui, |ui| {
                                ui.set_width(width);
                                let color = if *is_error { p.danger } else { p.success };
                                let dismiss = ui.horizontal(|ui| {
                                    let title = if *is_error { "Error" } else { "Server Launcher" };
                                    ui.label(RichText::new(title).size(12.0).strong().color(color));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.small_button(crate::lucide::X).hover_tip("Dismiss notification").clicked()
                                    }).inner
                                }).inner;
                                ui.add(egui::Label::new(RichText::new(message).size(11.5).color(p.text_primary)).wrap());
                                dismiss
                            }).inner
                    }).inner;
                if dismissed {
                    self.import_status_msg = None;
                }
            }
        }
    }
}
