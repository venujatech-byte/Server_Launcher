//! Draw the selected network and its attachment details.

use super::{view::{compose, subnet_text}, *};

impl Networks {
    pub(super) fn details(&self, ui: &mut Ui, blocked: bool) -> (Option<Action>, Option<String>) {
        let mut action = None;
        let mut focus = None;
        page::panel(ui, |ui| {
            let Some((id, inventory)) = self.selected.as_ref().zip(self.inventory.as_ref()) else {
                ui.label("Select a network to inspect it.");
                return;
            };
            let Some(network) = inventory.networks.iter().find(|network| &network.id == id) else {
                return;
            };
            let containers = inventory.containers.as_deref().unwrap_or(&[]);
            let attached = attachments(network, containers);
            let attached_ids = attached.iter().map(|row| row.id).collect::<HashSet<_>>();
            let unavailable = if blocked {
                Some("Wait for the engine connection and any network job to finish.")
            } else if inventory.containers.is_err() {
                Some("Verify container attachments first.")
            } else {
                network.protected()
            };

            ui.label(
                RichText::new(&network.name)
                    .text_style(egui::TextStyle::Heading)
                    .strong()
                    .color(page::theme(ui).text_primary),
            );
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        network.driver,
                        network.scope.as_deref().unwrap_or("Unknown")
                    ))
                    .color(page::theme(ui).text_muted),
                );
                if let Some(project) = compose(network) {
                    chip(ui, &format!("Compose project: {project}"), page::theme(ui).text_muted);
                }
                if network.system() {
                    chip(ui, "System", page::theme(ui).text_muted);
                }
            });
            ui.horizontal_wrapped(|ui| {
                let candidates = containers.iter().any(|container| {
                    container.supports_connect() && !attached_ids.contains(container.id.as_str())
                });
                let connect_reason = unavailable.or_else(|| {
                    (!candidates).then_some("No eligible container is available.")
                });
                if ui
                    .add_enabled(
                        connect_reason.is_none(),
                        page::focus_button(page::primary(ui, "Connect container")),
                    )
                    .on_disabled_hover_text(connect_reason.unwrap_or_default())
                    .clicked()
                {
                    action = Some(Action::Connect {
                        network: network.clone(),
                        container: None,
                    });
                }
                let remove_reason = unavailable.or_else(|| {
                    (!attached.is_empty()).then_some(
                        "Disconnect the attached containers before removing this network.",
                    )
                });
                if ui
                    .add_enabled(remove_reason.is_none(), egui::Button::new("Remove network"))
                    .on_disabled_hover_text(remove_reason.unwrap_or_default())
                    .clicked()
                {
                    action = Some(Action::Remove {
                        network: network.clone(),
                    });
                }
            });
            if let Some(reason) = network.protected() {
                ui.label(RichText::new(reason).color(page::theme(ui).text_muted));
            }
            if let Err(error) = &inventory.containers {
                ui.colored_label(
                    page::theme(ui).warning,
                    format!("Could not verify all network attachments: {error}"),
                );
            }
            egui::ScrollArea::vertical()
                .id_salt("docker-network-details")
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    let gateways = network
                        .ipam
                        .iter()
                        .flatten()
                        .filter_map(|entry| entry.gateway.as_deref())
                        .filter(|value| !value.is_empty())
                        .collect::<Vec<_>>()
                        .join(", ");
                    ui.columns(2, |columns| {
                        page::tile(&mut columns[0], "Driver", &network.driver);
                        page::tile(&mut columns[1], "Scope", network.scope.as_deref().unwrap_or("—"));
                    });
                    ui.columns(2, |columns| {
                        page::tile(&mut columns[0], "Subnet", &subnet_text(network));
                        page::tile(&mut columns[1], "Gateway", if gateways.is_empty() { "—" } else { &gateways });
                    });
                    ui.label(
                        RichText::new("Attached containers")
                            .strong()
                            .color(page::theme(ui).text_primary),
                    );
                    if attached.is_empty() && inventory.containers.is_ok() {
                        ui.label("No attached containers.");
                    } else if !attached.is_empty() {
                        ui.colored_label(
                            page::theme(ui).warning,
                            "Removal is blocked while containers are attached.",
                        );
                    }
                    for row in &attached {
                        ui.push_id(row.id, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(row.name).strong().color(page::theme(ui).text_primary));
                                chip(
                                    ui,
                                    row.state,
                                    if row.state == "running" {
                                        page::theme(ui).success
                                    } else {
                                        page::theme(ui).text_muted
                                    },
                                );
                                let reason = unavailable.or_else(|| {
                                    (!editable_network_state(row.state))
                                        .then_some("This container’s current state prevents disconnecting it.")
                                });
                                if ui
                                    .add_enabled(reason.is_none(), egui::Button::new("Disconnect"))
                                    .on_disabled_hover_text(reason.unwrap_or_default())
                                    .clicked()
                                {
                                    action = Some(Action::Disconnect {
                                        network: network.clone(),
                                        container: (row.id.into(), row.name.into()),
                                    });
                                }
                                if super::super::valid_container_id(row.id)
                                    && ui.add_enabled(!blocked, egui::Button::new("View container"))
                                        .on_disabled_hover_text("Wait for a verified network inventory.").clicked()
                                {
                                    focus = Some(row.id.into());
                                }
                            });
                            if let Some(endpoint) = row.endpoint {
                                let addresses = [endpoint.ipv4.as_str(), endpoint.ipv6.as_str()]
                                    .into_iter()
                                    .filter(|address| !address.is_empty())
                                    .collect::<Vec<_>>()
                                    .join(" · ");
                                if !addresses.is_empty() {
                                    ui.label(RichText::new(addresses).color(page::theme(ui).text_muted));
                                }
                            } else {
                                ui.label(RichText::new("Configured attachment").color(page::theme(ui).text_muted));
                            }
                        });
                    }
                });
        });
        (action, focus)
    }
}
