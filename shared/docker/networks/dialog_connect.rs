//! Draw eligible containers for a new network attachment.

use super::backend::{attachments, Container, Network};
use egui::{RichText, Ui};
use std::collections::HashSet;

pub(super) fn render(ui: &mut Ui, network: &Network, container: &mut Option<(String, String)>, live: &[Container]) -> bool {
    ui.label(RichText::new(&network.name).strong());
    let attached = attachments(network, live);
    let attached_ids =
        attached.iter().map(|row| row.id).collect::<HashSet<_>>();
    egui::ComboBox::from_id_salt("network-connect-container")
        .selected_text(
            container
                .as_ref()
                .map_or("Select a container", |(_, name)| name.as_str()),
        )
        .show_ui(ui, |ui| {
            for row in live.iter().filter(|row| {
                row.supports_connect()
                    && !attached_ids.contains(row.id.as_str())
            }) {
                let name = row.name.trim_start_matches('/');
                ui.selectable_value(
                    container,
                    Some((row.id.clone(), name.into())),
                    format!("{name} · {}", row.state),
                );
            }
        });
    container.is_some()
}
