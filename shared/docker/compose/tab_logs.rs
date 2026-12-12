//! Draws Compose logs using the selected project's pinned engine.

use crate::docker::{compose_actions, logs::Logs, Engine};
use egui::Ui;
use super::Project;

pub(super) fn render(ui: &mut Ui, logs: &mut Logs, engine: &Engine, project: Project, stale: bool) {
    let engine = engine.clone();
    logs.render_with(ui, stale, move |follow, cancel| {
        compose_actions::logs_command(&engine, &project, follow, cancel)
    });
}
