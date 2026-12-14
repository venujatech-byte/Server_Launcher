impl LauncherApp {
    fn settings_startup(
        &mut self,
        ui: &mut Ui,
        palette: &crate::theme::ThemePalette,
        actions: &mut SettingsActions,
    ) {
        settings_card(ui, palette, |ui| {
            let is_boot = crate::autostart::is_app_autostart_enabled();
            ui.horizontal(|ui| {
                panel_title(
                    ui,
                    palette,
                    &format!("{} Start at login", crate::lucide::ROCKET),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut boot_toggle = is_boot;
                    if render_modern_toggle_switch(ui, &mut boot_toggle, palette, "Start at login")
                    {
                        actions.toggle_boot = true;
                    }
                });
            });
            panel_help(
                ui,
                palette,
                "Open Server Launcher automatically when you sign in.",
            );

            let (text, background, foreground) = if is_boot {
                (
                    format!("{} Startup launch enabled", crate::lucide::CHECK),
                    palette.success_subtle,
                    palette.success,
                )
            } else {
                (
                    format!("{} Startup launch disabled", crate::lucide::CIRCLE),
                    palette.bg_button,
                    palette.text_muted,
                )
            };
            Frame::none()
                .fill(background)
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(9.0, 4.0))
                .show(ui, |ui| {
                    ui.label(RichText::new(text).size(10.5).strong().color(foreground));
                });
        });

        let previous = (self.ssh_idle, self.ssh_probe_timeouts);
        settings_card(ui, palette, |ui| {
            use crate::config::SshIdleMode;

            panel_title(ui, palette, "SSH command timeout");
            panel_help(
                ui,
                palette,
                "Applies to commands launched from the SSH Servers page.",
            );
            let modes = [
                (
                    SshIdleMode::PageOrWindowInactive,
                    "When the SSH page or window is inactive",
                ),
                (SshIdleMode::WindowInactive, "When the window is inactive"),
                (SshIdleMode::Never, "Keep connections open"),
            ];
            panel_control(ui, palette, "Close idle connections", None, |ui| {
                let selected = modes
                    .iter()
                    .find(|(mode, _)| *mode == self.ssh_idle.mode)
                    .unwrap()
                    .1;
                egui::ComboBox::from_id_salt("ssh_idle_mode")
                    .width(ui.available_width().min(270.0))
                    .selected_text(selected)
                    .truncate()
                    .show_ui(ui, |ui| {
                        for (mode, label) in modes {
                            ui.selectable_value(&mut self.ssh_idle.mode, mode, label);
                        }
                    })
                    .response
                    .hover_tip(selected);
            });
            panel_control(ui, palette, "Inactive for", None, |ui| {
                ui.add_enabled(
                    self.ssh_idle.mode != SshIdleMode::Never,
                    egui::DragValue::new(&mut self.ssh_idle.minutes)
                        .range(1..=120)
                        .suffix(" min"),
                )
                .hover_tip("Continuous time inactive before closing the local SSH connection");
            });
        });

        settings_card(ui, palette, |ui| {
            panel_title(ui, palette, "SSH probe timeouts");
            panel_help(ui, palette, "Applies the next time a test or scan starts.");
            panel_control(ui, palette, "Connection test", None, |ui| {
                ui.add(
                    egui::DragValue::new(&mut self.ssh_probe_timeouts.connection_test_seconds)
                        .range(5..=120)
                        .suffix(" s"),
                );
            });
            panel_control(ui, palette, "Port scan", None, |ui| {
                ui.add(
                    egui::DragValue::new(&mut self.ssh_probe_timeouts.port_scan_seconds)
                        .range(5..=120)
                        .suffix(" s"),
                );
            });
        });
        if previous != (self.ssh_idle, self.ssh_probe_timeouts) {
            self.persist_config();
        }
    }
}
