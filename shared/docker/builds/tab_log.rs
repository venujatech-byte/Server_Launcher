//! Draws the build log using the result's secret-output policy.

use crate::docker::page;
use egui::Ui;
use super::Progress;

pub(super) fn render(ui: &mut Ui, progress: &Progress) {
    page::code(ui, if !progress.show_job_output {
        "Build output is hidden for builds that use a secret file."
    } else if progress.log.is_empty() {
        "No build output yet."
    } else {
        &progress.log
    });
}
