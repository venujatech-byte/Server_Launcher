//! Draws the build log using the result's secret-output policy.

use crate::docker::page;
use egui::Ui;

pub(super) fn render(ui: &mut Ui, show_output: bool, output: Option<&str>) {
    let text = match (show_output, output) {
        (false, _) => "Build output is hidden for builds that use a secret file.",
        (_, None | Some("")) => "No build output yet.",
        (_, Some(log)) => log,
    };
    page::code(ui, text);
}
