#[allow(dead_code)]
impl LauncherApp {
    pub fn render_adb_tauri_handoff(
        &mut self,
        ctx: &egui::Context,
        adb_dev: &crate::config::AdbDeviceConfig,
    ) {
        if self.adb_tauri_opened.insert(adb_dev.serial.clone()) {
            self.launch_adb_tauri_window(adb_dev);
        }

        let palette = self.palette();
        egui::CentralPanel::default()
            .frame(Frame::none().fill(palette.bg_main))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space((ui.available_height() * 0.28).max(48.0));
                    ui.label(
                        RichText::new(crate::lucide::SMARTPHONE)
                            .font(egui::FontId::new(30.0, egui::FontFamily::Proportional))
                            .color(palette.accent),
                    );
                    ui.add_space(14.0);
                    ui.heading("DroidM");
                    ui.label(
                        RichText::new(format!("{} · {}", adb_dev.name, adb_dev.serial))
                            .color(palette.text_secondary),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Device management opens in a separate DroidM window.")
                            .color(palette.text_muted),
                    );
                    ui.add_space(18.0);
                    if ui.button("Open DroidM").clicked() {
                        self.launch_adb_tauri_window(adb_dev);
                    }
                });
            });
    }

    fn launch_adb_tauri_window(
        &mut self,
        adb_dev: &crate::config::AdbDeviceConfig,
    ) {
        let p = self.palette();
        let hex = |c: egui::Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
        let accent = hex(p.accent);
        let bg = hex(p.bg_app);
        let sidebar = hex(p.bg_sidebar);
        let card = hex(p.bg_card);
        let button = hex(p.bg_button);
        let subtle = hex(p.bg_subtle);
        let accent_text = hex(p.accent_text);
        let theme_id = self.theme.id_str();
        match std::env::current_exe() {
            Ok(exe) => {
                let mut command = std::process::Command::new(exe);
                command
                    .arg(format!("--adb-cockpit={}", adb_dev.serial))
                    .env("SERVER_LAUNCHER_ADB_THEME", theme_id)
                    .env("SERVER_LAUNCHER_ADB_ACCENT", accent)
                    .env("SERVER_LAUNCHER_ADB_BG", bg)
                    .env("SERVER_LAUNCHER_ADB_SIDEBAR", sidebar)
                    .env("SERVER_LAUNCHER_ADB_CARD", card)
                    .env("SERVER_LAUNCHER_ADB_BUTTON", button)
                    .env("SERVER_LAUNCHER_ADB_WELL", subtle)
                    .env("SERVER_LAUNCHER_ADB_ACCENT_TEXT", accent_text);
                match command.spawn() {
                    Ok(_) => {
                        self.adb_status_msg = Some((
                            format!("DroidM opened for {}", adb_dev.name),
                            false,
                            Instant::now(),
                        ));
                    }
                    Err(error) => {
                        self.adb_status_msg = Some((
                            format!("Could not open DroidM: {error}"),
                            true,
                            Instant::now(),
                        ));
                    }
                }
            }
            Err(error) => {
                self.adb_status_msg = Some((
                    format!("Could not find application executable: {error}"),
                    true,
                    Instant::now(),
                ));
            }
        }
    }
}
