//! Draws the reviewed Dockerfile for the selected build.

use crate::docker::page;
use egui::Ui;

pub(super) fn render(ui: &mut Ui, dockerfile: &str) {
    page::code(ui, if dockerfile.is_empty() { "Preview unavailable." } else { dockerfile });
}
