//! Draw the optional volume and orphan removal controls for Compose Down.

use super::Options;
use crate::docker::page;
use egui::Ui;

pub(super) fn render(ui: &mut Ui, options: &mut Options) {
    ui.colored_label(
        page::theme(ui).warning,
        "Down removes the selected project’s service containers and its Compose networks.",
    );
    ui.checkbox(&mut options.volumes, "Also remove volumes");
    if options.volumes {
        ui.colored_label(page::theme(ui).danger, "Deletes named volumes declared in these files and anonymous volumes attached to this project’s containers.");
    } else {
        ui.label("Volumes will be kept.");
    }
    ui.checkbox(&mut options.orphans, "Also remove orphan containers");
    if options.orphans {
        ui.colored_label(
            page::theme(ui).warning,
            "Removes containers whose services are absent from these files.",
        );
    } else {
        ui.label("Orphan containers will be kept.");
    }
}
