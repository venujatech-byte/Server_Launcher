pub mod actions;
#[path = "../../../shared/apps/install.rs"]
mod install;
#[cfg(windows)]
#[path = "../../../shared/apps/winget_job.rs"]
pub(crate) mod winget_job;
#[path = "../../../shared/apps/package_jobs.rs"]
mod package_jobs;
#[path = "../../../shared/apps/package_history.rs"]
pub(crate) mod package_history;
pub mod model;
#[path = "../../../shared/apps/remote.rs"]
mod remote;
pub mod ui;

#[cfg(target_os = "linux")]
#[path = "../../../shared/apps/linux.rs"]
pub mod linux;
#[cfg(target_os = "windows")]
pub mod windows;

include!("../../../shared/apps/manager.rs");

impl AppsManagerState {
    fn apply_update_results(&mut self, updates: &HashMap<String, String>) {
        for app in &mut self.apps {
            app.update_available = if cfg!(windows) && app.source != AppSource::Winget {
                None
            } else {
                updates.get(&app.id).cloned()
            };
        }
    }
}
