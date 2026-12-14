impl LauncherApp {
    fn show_ssh_workspace(&mut self, ctx: &Context, p: &crate::theme::ThemePalette) {
        // ═════════════════════════════════════════════════════════════════
        // SSH REMOTE PC DASHBOARD
        // ═════════════════════════════════════════════════════════════════
        egui::CentralPanel::default()
            .frame(
                Frame::none()
                    .fill(p.bg_main)
                    .inner_margin(egui::Margin {
                        left: 0.0,
                        right: 16.0,
                        top: 4.0,
                        bottom: 6.0,
                    }),
            )
            .show(ctx, |ui| {
                let machine_id = self.selected_machine.clone();
                ui.push_id(("ssh_workspace", &machine_id), |ui| self.render_remote_pc_dashboard(ui, &machine_id));
            });
    }
}
