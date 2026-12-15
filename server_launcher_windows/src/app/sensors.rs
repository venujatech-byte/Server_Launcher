use super::*;

mod bluetooth;
mod cpu;
mod data_usage;
mod gpu;
mod overview;
mod power;
mod processes;
mod ram;
mod storage;
mod temperature;
mod wifi;

const WINDOWS_EDITION: bool = true;
include!("../../../shared/app/sensors/navigation.rs");
include!("../../../shared/app/sensors/dashboard.rs");

fn platform_hardware_access(app: &mut LauncherApp, ui: &mut Ui, host_id: Option<&str>) {
    app.render_sensor_hardware_access(ui, host_id);
}

impl LauncherApp {
    fn refresh_local_sensors_if_due(&mut self, ui: &Ui) {
        let native_pending = self.sensors_snapshot.windows_native_sample_pending;
        if native_pending && self.sensors_refresh_interval == 0 {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
        let elapsed = self.last_sensors_refresh.elapsed();
        let finish_manual_sample = native_pending && self.sensors_refresh_interval == 0
            && elapsed >= Duration::from_millis(500);
        if finish_manual_sample || (self.sensors_refresh_interval > 0
            && elapsed >= Duration::from_secs(self.sensors_refresh_interval as u64))
        {
            let include_top = (self.sensors_subtab == SensorsSubTab::TopApps
                && self.sensors_top_apps_visited)
                || self.sensors_subtab == SensorsSubTab::Ram;
            self.trigger_local_sensors_query(include_top, Some(ui.ctx().clone()));
            self.last_sensors_refresh = Instant::now();
        }
        if self.sensors_refresh_interval > 0 {
            let interval = Duration::from_secs(self.sensors_refresh_interval as u64);
            ui.ctx().request_repaint_after(interval.saturating_sub(self.last_sensors_refresh.elapsed()));
        }
    }

    pub(in crate::app) fn render_sensor_hardware_access(
        &mut self,
        ui: &mut Ui,
        host_id: Option<&str>,
    ) {
        if host_id.is_some() || !cfg!(target_os = "linux") {
            return;
        }
        let key = PendingSudoAction::UnlockSensorAccess.key(None);
        let busy = self
            .systemd_actions_in_flight
            .lock()
            .unwrap()
            .contains(&key);
        let label = if self.sensors_snapshot.hardware_access_unlocked {
            "Refresh protected sensors"
        } else {
            "Unlock hardware sensors"
        };
        let tooltip = self
            .sensors_snapshot
            .hardware_access_error
            .as_deref()
            .or_else(|| {
                self.service_action_msg.as_deref().filter(|message| {
                    message.starts_with("Error: Hardware probe")
                        || message.starts_with("Error: Could not start hardware")
                })
            })
            .unwrap_or("Take a read-only snapshot of protected hardware readings.");
        if ui
            .add_enabled(!busy, egui::Button::new(label))
            .hover_tip(tooltip)
            .clicked()
        {
            self.service_action_msg = None;
            self.queue_systemd_action(PendingSudoAction::UnlockSensorAccess, None, None);
        }
        ui.add_space(6.0);
    }
}
