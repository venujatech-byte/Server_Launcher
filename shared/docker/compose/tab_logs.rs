//! Draws Compose logs using the selected project's pinned engine.

use crate::docker::{compose_actions, logs::Logs, Engine};
use egui::Ui;
use super::Project;

pub(super) fn render(ui: &mut Ui, logs: &mut Logs, engine: &Engine, project: &Project, stale: bool) {
    logs.render_session(ui, stale, false, || {
        let engine = engine.clone();
        let project = project.clone();
        move |follow, cancel: &std::sync::atomic::AtomicBool| {
            compose_actions::logs_command(&engine, &project, follow, cancel)
        }
    });
}
