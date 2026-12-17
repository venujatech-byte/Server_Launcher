use super::*;

impl LauncherApp {
    // ─────────────────────────────────────────────────────────────────────────
    // SENSORS PAGE: Bluetooth Dashboard
    // ─────────────────────────────────────────────────────────────────────────
    pub(in crate::app) fn render_sensors_bluetooth_page(&mut self, ui: &mut Ui, snap: &crate::sensors::SystemSensorsSnapshot, host_id: Option<&str>) {
        self.render_bluetooth_dashboard(ui, snap, host_id);
    }
}

include!("../../../../shared/app/sensors/bluetooth.rs");
