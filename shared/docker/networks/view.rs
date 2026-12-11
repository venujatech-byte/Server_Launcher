//! Render the resource list, details, and attachment state.

use super::*;

impl Networks {
    pub(super) fn list(&mut self, ui: &mut Ui) -> Option<String> {
        let mut selection = None;
        page::panel(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                page::search(ui, &mut self.search, "Search networks");
                page::filter(ui, &mut self.filter, Filter::All, "All");
                page::filter(ui, &mut self.filter, Filter::Compose, "Compose");
                page::filter(ui, &mut self.filter, Filter::System, "System");
            });
            if let Some(error) = &self.error {
                ui.colored_label(page::theme(ui).danger, error);
            }
            let Some(inventory) = &self.inventory else {
                if self.pending.is_some() {
                    page::loading_rows(ui, "Loading networks…");
                }
                return;
            };
            if inventory.networks.is_empty() {
                ui.label("No networks on this engine.");
                return;
            }
            let count_width = 84.0;
            let badge_width = 60.0;
            let width = (ui.available_width() - count_width - badge_width - 26.0
                - 4.0 * ui.spacing().item_spacing.x).max(0.0);
            let widths = [width * 0.44, width * 0.21, width * 0.35];
            page::table_header(ui, &[
                ("NETWORK", widths[0]),
                ("DRIVER", widths[1]),
                ("SUBNET", widths[2]),
                ("CONTAINERS", count_width),
            ]);
            self.visible.update(&self.search, self.filter, &inventory.networks, |network, filter, query| {
                let matches_filter = match filter {
                    Filter::All => true,
                    Filter::System => network.system(),
                    Filter::Compose => compose(network).is_some(),
                };
                matches_filter && network.name.to_lowercase().contains(query)
            });
            if self.visible.rows.is_empty() {
                ui.label("No networks match these filters.");
                return;
            }
            let row_content = ui.spacing().interact_size.y.max(20.0);
            egui::ScrollArea::vertical()
                .id_salt("docker-network-list")
                .max_height(ui.available_height())
                .show_rows(ui, row_content + 8.0, self.visible.rows.len(), |ui, range| {
                    for index in range {
                        let network = &inventory.networks[self.visible.rows[index]];
                        let selected = self.selected.as_deref() == Some(&network.id);
                        let fill = if selected {
                            page::theme(ui).bg_card_active
                        } else if index % 2 == 0 {
                            page::theme(ui).bg_subtle
                        } else {
                            page::theme(ui).bg_card
                        };
                        ui.push_id(&network.id, |ui| {
                            egui::Frame::none()
                                .fill(fill)
                                .rounding(6.0)
                                .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.set_min_height(row_content);
                                    ui.horizontal(|ui| {
                                        let name = egui::Label::new(
                                            RichText::new(&network.name).strong().color(page::theme(ui).text_primary),
                                        )
                                        .truncate()
                                        .halign(egui::Align::Min)
                                        .sense(egui::Sense::click());
                                        if page::table_label(ui, widths[0], name)
                                            .on_hover_text(&network.name)
                                            .clicked()
                                        {
                                            selection = Some(network.id.clone());
                                        }
                                        cell(ui, &network.driver, widths[1], page::theme(ui).text_primary);
                                        cell(ui, &subnet_text(network), widths[2], page::theme(ui).text_primary);
                                        let count = inventory.counts.get(&network.id)
                                            .map_or_else(|| "Unknown".to_owned(), usize::to_string);
                                        cell(ui, &count, count_width, page::theme(ui).text_primary);
                                        if network.system() {
                                            page::column(ui, badge_width, 20.0, |ui| {
                                                chip(ui, "System", page::theme(ui).text_muted);
                                            });
                                        }
                                    });
                                });
                        });
                    }
                });
        });
        selection
    }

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
                        page::primary(ui, "Connect container"),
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

fn compose(network: &Network) -> Option<&str> {
    network
        .compose
        .as_deref()
        .filter(|project| !project.is_empty())
}

fn subnet_text(network: &Network) -> String {
    let list = network
        .ipam
        .iter()
        .flatten()
        .filter_map(|entry| entry.subnet.as_deref())
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    if list.is_empty() {
        "—".into()
    } else {
        list.join(", ")
    }
}
