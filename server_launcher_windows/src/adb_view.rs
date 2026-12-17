include!("../../shared/adb/view.rs");

impl LauncherApp {
    fn start_adb_setup(&mut self, ctx: &egui::Context) {
        if self.adb_setup_result.is_some() {
            return;
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        self.adb_setup_result = Some(receiver);
        self.adb_status_msg = None;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(crate::adb::setup_platform_tools());
            ctx.request_repaint();
        });
    }

    fn poll_adb_setup(&mut self) {
        if let Some(result) = self.adb_setup_result.as_ref().and_then(|receiver| match receiver.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err("Android setup ended unexpectedly.".into())),
        }) {
            self.adb_setup_result = None;
            match result {
                Ok(devices) => self.adb_detected_devices = devices,
                Err(error) => {
                    self.adb_detected_devices.clear();
                    self.adb_status_msg = Some((error, true, Instant::now()));
                }
            }
        }
    }

    fn show_adb_setup_status(&self, ui: &mut Ui, danger: Color32) -> bool {
        if self.adb_setup_result.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Preparing Android Platform-Tools…");
            });
        } else if let Some((error, true, _)) = &self.adb_status_msg {
            ui.colored_label(danger, error);
        } else {
            return false;
        }
        true
    }
}
