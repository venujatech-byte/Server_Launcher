include!("../../shared/adb/view.rs");

impl LauncherApp {
    fn start_adb_setup(&mut self, _: &egui::Context) {
        self.adb_detected_devices = crate::adb::list_devices();
    }

    // Linux discovery finishes synchronously; no setup worker or progress UI.
    fn poll_adb_setup(&mut self) {}

    fn show_adb_setup_status(&self, _: &mut Ui, _: Color32) -> bool {
        false
    }
}
