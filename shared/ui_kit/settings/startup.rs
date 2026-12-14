impl LauncherApp {
    fn settings_startup(
        &mut self,
        ui: &mut Ui,
        palette: &crate::theme::ThemePalette,
        actions: &mut SettingsActions,
    ) {
        // AUTOSTART CARD
        settings_card(ui, palette,
            |ui| {
                let is_boot = crate::autostart::is_app_autostart_enabled();

                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} Start at login", crate::lucide::ROCKET)).size(13.0).strong().color(palette.text_primary));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut boot_toggle = is_boot;
                        if render_modern_toggle_switch(ui, &mut boot_toggle, palette, "Start at login") {
                            actions.toggle_boot = true;
                        }
                    });
                });

                ui.add_space(4.0);
                ui.label(RichText::new("Open Server Launcher automatically when you sign in.").size(11.0).color(palette.text_muted));
                ui.add_space(12.0);

                let (status_txt, status_bg, status_fg) = if is_boot {
                    (format!("{} Startup launch enabled", crate::lucide::CHECK), palette.success_subtle, palette.success)
                } else {
                    (format!("{} Startup launch disabled", crate::lucide::CIRCLE), palette.bg_subtle, palette.text_muted)
                };

                Frame::none()
                    .fill(status_bg)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new(status_txt).size(11.0).strong().color(status_fg));
                    });
            });
        let previous = (self.ssh_idle, self.ssh_probe_timeouts);
        settings_card(ui, palette,
            |ui| {
                use crate::config::SshIdleMode;
                ui.label(RichText::new("SSH command timeout").size(13.0).strong().color(palette.text_primary));
                ui.label(RichText::new("Applies to commands launched from the SSH Servers page.").size(10.5).color(palette.text_muted));
                let modes = [
                    (SshIdleMode::PageOrWindowInactive, "When the SSH page or window is inactive"),
                    (SshIdleMode::WindowInactive, "When the window is inactive"),
                    (SshIdleMode::Never, "Keep connections open"),
                ];
                let selected = modes.iter().find(|(mode, _)| *mode == self.ssh_idle.mode).unwrap().1;
                egui::ComboBox::from_id_salt("ssh_idle_mode")
                    .selected_text(selected).show_ui(ui, |ui| {
                        for (mode, label) in modes {
                            ui.selectable_value(&mut self.ssh_idle.mode, mode, label);
                        }
                    });
                ui.add_enabled(
                    self.ssh_idle.mode != SshIdleMode::Never,
                    egui::DragValue::new(&mut self.ssh_idle.minutes).range(1..=120).suffix(" min"),
                ).hover_tip("Continuous time inactive before closing the local SSH connection");
                ui.add_space(5.0);
                ui.label(RichText::new("SSH probe timeouts").size(13.0).strong().color(palette.text_primary));
                ui.horizontal_wrapped(|ui| {
                    ui.label("Connection test");
                    ui.add(egui::DragValue::new(&mut self.ssh_probe_timeouts.connection_test_seconds)
                        .range(5..=120).suffix(" s"));
                    ui.label("Port scan");
                    ui.add(egui::DragValue::new(&mut self.ssh_probe_timeouts.port_scan_seconds)
                        .range(5..=120).suffix(" s"));
                });
                ui.label(RichText::new("Applies the next time a test or scan starts.").size(10.5).color(palette.text_muted));
            });
        if previous != (self.ssh_idle, self.ssh_probe_timeouts) {
            self.persist_config();
        }
    }
}
