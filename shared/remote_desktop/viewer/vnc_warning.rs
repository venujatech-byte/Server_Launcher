impl Viewer {
    fn show_vnc_warning(&mut self, ctx: &egui::Context) {
        let mut choice = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.with_layout(
                egui::Layout::centered_and_justified(egui::Direction::TopDown),
                |ui| {
                    egui::Frame::none()
                        .fill(ui.visuals().widgets.noninteractive.bg_fill)
                        .rounding(egui::Rounding::same(12.0))
                        .inner_margin(egui::Margin::same(24.0))
                        .show(ui, |ui| {
                            ui.set_max_width(520.0);
                            ui.heading("Direct VNC is not encrypted");
                            ui.add_space(8.0);
                            ui.label(format!(
                                "The connection to {} will send screen data and input without transport encryption. Use an SSH tunnel when possible.",
                                self.host_name
                            ));
                            ui.add_space(16.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.button("Use SSH tunnel").clicked() {
                                    choice = Some(0);
                                }
                                if ui.button("Continue directly").clicked() {
                                    choice = Some(1);
                                }
                                if ui.button("Cancel").clicked() {
                                    choice = Some(2);
                                }
                            });
                        });
                },
            );
        });
        match choice {
            Some(0) => {
                if let Some(host) = &mut self.session_host {
                    if let Some(profile) = &mut host.vnc {
                        profile.tunnel_via_ssh = true;
                    }
                }
                self.confirm_unencrypted_vnc = false;
                ctx.request_repaint();
            }
            Some(1) => {
                self.confirm_unencrypted_vnc = false;
                ctx.request_repaint();
            }
            Some(2) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            _ => {}
        }
    }
}
