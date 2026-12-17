//! Draws the selected build context and reviewed upload summary.

use egui::Ui;
use super::Record;

pub(super) fn render(ui: &mut Ui, record: &Record) {
    ui.label(format!("Project folder: {}", record.spec.directory));
    ui.label(format!("Dockerfile: {}", record.spec.dockerfile));
    if let Some((count, bytes)) = record.upload {
        ui.label(format!("Reviewed local snapshot: {count} files · {bytes} bytes"));
    }
    ui.label("Docker applies the project’s .dockerignore when reading the context.");
}
