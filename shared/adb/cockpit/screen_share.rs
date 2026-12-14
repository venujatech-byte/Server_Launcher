#[allow(dead_code)]
impl LauncherApp {
    // ─────────────────────────────────────────────────────────────────────────
    // TAB 2: SCREEN SHARE (BUILT-IN EMBEDDED & SCRCPY DUAL MODES)
    // ─────────────────────────────────────────────────────────────────────────
    fn render_adb_screenshare_tab(&mut self, ui: &mut Ui, adb_dev: &crate::config::AdbDeviceConfig) {
        let p = self.palette();
        let serial = adb_dev.serial.clone();

        // 1. Dual Mode Switcher Bar
        Frame::none()
            .fill(p.bg_card)
            .rounding(Rounding::same(10.0))
            .inner_margin(egui::Margin::symmetric(14.0, 8.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let is_builtin = self.adb_mirror_mode == AdbScreenMirrorMode::BuiltIn;
                    let is_scrcpy = self.adb_mirror_mode == AdbScreenMirrorMode::Scrcpy;
                    let is_scrcpy_on = self.is_scrcpy_active(&serial);

                    let btn_builtin = egui::Button::new(
                        RichText::new("📱 Built-in Embedded View")
                            .size(11.0)
                            .strong()
                            .color(if is_builtin { Color32::WHITE } else { p.text_secondary }),
                    )
                    .fill(if is_builtin { p.accent } else { Color32::TRANSPARENT })
                    .rounding(Rounding::same(6.0));
                    if ui.add(btn_builtin).clicked() {
                        self.adb_mirror_mode = AdbScreenMirrorMode::BuiltIn;
                    }

                    let scrcpy_tag = if is_scrcpy_on { "⚡ scrcpy HD Mirror (Active)" } else { "⚡ scrcpy HD Mirror" };
                    let scrcpy_col = if is_scrcpy {
                        Color32::WHITE
                    } else if is_scrcpy_on {
                        Color32::from_rgb(34, 197, 94)
                    } else {
                        p.text_secondary
                    };
                    let btn_scrcpy = egui::Button::new(
                        RichText::new(scrcpy_tag)
                            .size(11.0)
                            .strong()
                            .color(scrcpy_col),
                    )
                    .fill(if is_scrcpy { Color32::from_rgb(2, 132, 199) } else { Color32::TRANSPARENT })
                    .rounding(Rounding::same(6.0));
                    if ui.add(btn_scrcpy).clicked() {
                        self.adb_mirror_mode = AdbScreenMirrorMode::Scrcpy;
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if is_scrcpy_on {
                            let btn_stop = egui::Button::new(RichText::new("■ Stop scrcpy").size(10.5).color(Color32::WHITE))
                                .fill(p.danger)
                                .rounding(Rounding::same(6.0));
                            if ui.add(btn_stop).hover_tip("Terminate active external scrcpy process").clicked() {
                                self.launch_scrcpy_for_device(&serial);
                            }
                        } else {
                            let btn_launch = egui::Button::new(RichText::new("⚡ Quick Launch scrcpy").size(10.5).color(Color32::from_rgb(56, 189, 248)))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(6.0));
                            if ui.add(btn_launch).hover_tip("Launch high-performance external scrcpy window").clicked() {
                                self.launch_scrcpy_for_device(&serial);
                            }
                        }
                    });
                });
            });

        ui.add_space(6.0);

        match self.adb_mirror_mode {
            AdbScreenMirrorMode::BuiltIn => {
                self.render_adb_builtin_mirror(ui, &serial);
            }
            AdbScreenMirrorMode::Scrcpy => {
                self.render_adb_scrcpy_panel(ui, &serial);
            }
        }
    }
}
