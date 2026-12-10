//! Draw the network and container selected for disconnection.

use crate::docker::page;
use egui::{RichText, Ui};

pub(super) fn render(ui: &mut Ui, network: &str, name: &str) {
    ui.label(RichText::new(format!("{name} · {network}")).strong());
    ui.colored_label(
        page::theme(ui).warning,
        "Disconnecting can interrupt traffic to this container.",
    );
}
