use super::*;

include!("../../../../shared/app/sensors/process_dialogs.rs");

include!("../../../../shared/app/sensors/top_apps_table.rs");

const SUPPORTS_FOREGROUND_GROUPS: bool = !cfg!(windows);
const TOOLBAR_BACKGROUND_GROUP: &str = if cfg!(windows) { "Processes" } else { "Other processes" };

include!("../../../../shared/app/sensors/process_actions.rs");

impl LauncherApp {
    pub(in crate::app) fn render_sensors_top_apps_tab(
        &mut self,
        ui: &mut Ui,
        snap: &crate::sensors::SystemSensorsSnapshot,
        host_id: Option<&str>,
    ) {
        let local_windows = cfg!(windows) && host_id.is_none();

        if let Some(action) = self.process_table_action(ui, snap, host_id, local_windows) {
            #[cfg(windows)]
            if host_id.is_none() {
                match action {
                    ProcAction::ForceStop { pid } => {
                        let start = snap.top_apps.iter().find(|process| process.pid == pid).and_then(|process| process.start_marker);
                        self.sensors_top_apps_status_msg = Some(match crate::procmgr::force_stop_windows_process(pid, start) {
                            Ok(()) => (format!("Stopped process {pid}"), false, Instant::now()),
                            Err(error) => (format!("Failed to stop process {pid}: {error}"), true, Instant::now()),
                        });
                    }
                    ProcAction::Terminate { pid } => {
                        let start = snap.top_apps.iter().find(|process| process.pid == pid).and_then(|process| process.start_marker);
                        self.sensors_top_apps_status_msg = Some(match crate::procmgr::graceful_stop_windows_process(pid, start) {
                            Ok(()) => (format!("Stop requested for process {pid}"), false, Instant::now()),
                            Err(error) => (format!("Failed to stop process {pid}: {error}"), true, Instant::now()),
                        });
                    }
                    _ => self.sensors_top_apps_status_msg = Some(("Linux process inspection, affinity, priority and pause actions are unavailable locally. Use Windows Task Manager.".into(), true, Instant::now())),
                }
                return;
            }
            self.run_process_action(ui, snap, host_id, action);
        }
    }
}

fn render_task_manager_link(app: &mut LauncherApp, ui: &mut Ui, host_id: Option<&str>) {
    let local_windows = cfg!(windows) && host_id.is_none();
    if local_windows && ui.small_button(crate::lucide::EXTERNAL_LINK)
        .hover_tip("Open Windows Task Manager").clicked()
    {
        if let Err(error) = std::process::Command::new("taskmgr.exe").spawn() {
            app.sensors_top_apps_status_msg = Some((
                format!("Could not open Task Manager: {error}"), true, Instant::now(),
            ));
        }
    }
}
