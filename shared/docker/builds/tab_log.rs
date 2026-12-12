//! Draws the build log using the result's secret-output policy.

use crate::docker::page;
use egui::Ui;
use super::Progress;

pub(super) fn render(ui: &mut Ui, progress: &Progress) {
    let text = match (progress.show_job_output, progress.job_output.as_deref()) {
        (false, _) => "Build output is hidden for builds that use a secret file.",
        (_, None | Some("")) => "No build output yet.",
        (_, Some(log)) => log,
    };
    page::code(ui, text);
}
