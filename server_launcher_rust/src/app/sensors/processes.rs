use super::*;

include!("../../../../shared/app/sensors/process_dialogs.rs");

include!("../../../../shared/app/sensors/top_apps_table.rs");

const SUPPORTS_FOREGROUND_GROUPS: bool = true;
const TOOLBAR_BACKGROUND_GROUP: &str = "Other processes";

include!("../../../../shared/app/sensors/process_actions.rs");

impl LauncherApp {
    pub(in crate::app) fn render_sensors_top_apps_tab(&mut self, ui: &mut Ui, snap: &crate::sensors::SystemSensorsSnapshot, host_id: Option<&str>) {
        if let Some(action) = self.process_table_action(ui, snap, host_id, false) {
            self.run_process_action(ui, snap, host_id, action);
        }
    }
}

fn render_task_manager_link(_app: &mut LauncherApp, _ui: &mut Ui, _host_id: Option<&str>) {}
