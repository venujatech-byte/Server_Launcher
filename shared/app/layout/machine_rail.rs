impl LauncherApp {
    fn show_machine_rail(&mut self, ctx: &Context, p: &crate::theme::ThemePalette, listener_dialog_open: bool) {
        // ═════════════════════════════════════════════════════════════════════
        // LEFT MACHINES NAV BAR (Switch between This PC and SSH Remotes)
        // ═════════════════════════════════════════════════════════════════════
        egui::SidePanel::left("machines_nav_bar")
            .resizable(false)
            .exact_width(MACHINE_RAIL_WIDTH)
            .show_separator_line(false)
            .frame(
                Frame::none()
                    .fill(p.bg_machines_nav)
                    .inner_margin(egui::Margin {
                        left: 6.0,
                        right: 6.0,
                        top: 10.0,
                        bottom: 10.0,
                    }),
            )
            .show(ctx, |ui| {
                if listener_dialog_open { ui.disable(); }
                ui.set_width(ui.available_width());
                ui.set_min_width(ui.available_width());
                self.render_machines_nav_bar(ui);
            });
    }
}
