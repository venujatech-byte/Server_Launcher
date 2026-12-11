//! Draw the selected network and its attachment details.

use super::{
    view::{compose, subnet_text},
    *,
};
use crate::docker::ui_kit::{copy_value, detail_card, detail_fact, removal_notice};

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
            let p = page::theme(ui);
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
            let scope = network.scope.as_deref().unwrap_or("Unknown");
            page::detail_header(
                ui,
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::Label::new(RichText::new(&network.name).heading().strong())
                                .truncate(),
                        )
                        .on_hover_text(&network.name);
                        chip(ui, &network.driver, p.info);
                        chip(ui, scope, p.text_muted);
                        if network.system() {
                            chip(ui, "System", p.text_muted);
                        }
                    });
                },
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let candidates = containers.iter().any(|container| {
                            container.supports_connect()
                                && !attached_ids.contains(container.id.as_str())
                        });
                        let connect_reason = unavailable.or_else(|| {
                            (!candidates).then_some("No eligible container is available.")
                        });
                        let remove_reason = unavailable.or_else(|| {
                            (!attached.is_empty()).then_some(
                                "Disconnect the attached containers before removing this network.",
                            )
                        });
                        let icon = if remove_reason.is_some() {
                            crate::lucide::LOCK
                        } else {
                            crate::lucide::TRASH
                        };
                        if ui
                            .add_enabled(
                                remove_reason.is_none(),
                                page::focus_button(
                                    egui::Button::new(format!("{icon}  Remove"))
                                        .fill(p.danger_subtle),
                                ),
                            )
                            .on_disabled_hover_text(remove_reason.unwrap_or_default())
                            .clicked()
                        {
                            action = Some(Action::Remove {
                                network: network.clone(),
                            });
                        }
                        let label = format!("{}  Connect container", crate::lucide::PLUS);
                        if ui
                            .add_enabled(
                                connect_reason.is_none(),
                                page::focus_button(page::primary(ui, &label)),
                            )
                            .on_disabled_hover_text(connect_reason.unwrap_or_default())
                            .clicked()
                        {
                            action = Some(Action::Connect {
                                network: network.clone(),
                                container: None,
                            });
                        }
                    });
                },
            );
            if let Some(project) = compose(network) {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(p.text_muted, "Part of Compose project");
                    chip(ui, project, p.info);
                });
            }
            if let Some(reason) = network.protected() {
                ui.colored_label(p.text_muted, reason);
            }
            if let Err(error) = &inventory.containers {
                ui.colored_label(
                    p.warning,
                    format!("Could not verify all network attachments: {error}"),
                );
            }
            egui::ScrollArea::vertical()
                .id_salt("docker-network-details")
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    if !attached.is_empty() {
                        let reason = if attached.len() == 1 {
                            "One container is attached. Disconnect it before removing the network.".into()
                        } else {
                            format!("{} containers are attached. Disconnect them before removing the network.", attached.len())
                        };
                        removal_notice(ui, &reason);
                    }
                    let gateways = network.ipam.iter().flatten()
                        .filter_map(|entry| entry.gateway.as_deref())
                        .filter(|value| !value.is_empty())
                        .collect::<Vec<_>>().join(", ");
                    ui.columns(2, |columns| {
                        detail_fact(&mut columns[0], "Driver", true, |ui| {
                            ui.strong(&network.driver);
                        });
                        detail_fact(&mut columns[1], "Scope", true, |ui| {
                            ui.strong(scope);
                        });
                    });
                    ui.columns(2, |columns| {
                        detail_fact(&mut columns[0], "Subnet", true, |ui| {
                            let subnet = subnet_text(network);
                            ui.horizontal(|ui| {
                                ui.add(egui::Label::new(RichText::new(&subnet).monospace().strong()).truncate()).on_hover_text(&subnet);
                            });
                            if let Some((subnet, prefix)) = subnet.split_once('/') {
                                if let (Ok(base), Ok(prefix)) = (subnet.parse::<std::net::Ipv4Addr>(), prefix.parse::<u32>()) {
                                    if (1..=30).contains(&prefix) {
                                        let mask = u32::MAX << (32 - prefix);
                                        let in_use = attached.iter().filter(|row| {
                                            row.endpoint.and_then(|endpoint| endpoint.ipv4.split_once('/'))
                                                .and_then(|(ip, _)| ip.parse::<std::net::Ipv4Addr>().ok())
                                                .is_some_and(|ip| u32::from(ip) & mask == u32::from(base) & mask)
                                        }).count();
                                        let capacity = (1_u64 << (32 - prefix)) - 2;
                                        let caption = format!("{in_use} of {capacity} addresses in use");
                                        ui.add(egui::Label::new(RichText::new(&caption).color(p.text_muted)).truncate()).on_hover_text(caption);
                                    }
                                }
                            }
                        });
                        detail_fact(&mut columns[1], "Gateway", true, |ui| {
                            if gateways.is_empty() {
                                ui.label("—");
                            } else {
                                copy_value(ui, &gateways, "Copy gateway");
                                if network.driver == "bridge" {
                                    ui.add(egui::Label::new(RichText::new("Docker host side of the bridge").color(p.text_muted)).truncate())
                                        .on_hover_text("Docker host side of the bridge");
                                }
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.strong("Attached containers");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            chip(ui, &attached.len().to_string(), p.text_muted);
                        });
                    });
                    if attached.is_empty() && inventory.containers.is_ok() {
                        ui.colored_label(p.text_muted, "No attached containers.");
                    }
                    if attached.is_empty() {
                        return;
                    }
                    let width = ui.available_width().max(365.0);
                    let full_actions = width >= 455.0;
                    egui::ScrollArea::horizontal().id_salt("network-attachments")
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                        ui.set_width(width);
                        let gap = ui.spacing().item_spacing.x;
                        let actions_width = if full_actions { 148.0 } else { 60.0 };
                        let status_width = 82.0;
                        let ip_width = 114.0;
                        let row_height = ui.spacing().interact_size.y;
                        let name_width = width - 20.0 - 3.0 * gap - actions_width - status_width - ip_width;
                        ui.horizontal(|ui| {
                            ui.add_space(10.0);
                            ui.spacing_mut().item_spacing.x = gap;
                            page::cell(ui, "Container", name_width, p.text_muted);
                            page::cell(ui, "Status", status_width, p.text_muted);
                            page::cell(ui, "IP address", ip_width, p.text_muted);
                        });
                        for row in &attached {
                            let addresses = row.endpoint.map(|endpoint| {
                                [endpoint.ipv4.as_str(), endpoint.ipv6.as_str()]
                                    .into_iter().filter(|address| !address.is_empty())
                                    .collect::<Vec<_>>().join(" · ")
                            });
                            let reason = unavailable.or_else(|| {
                                (!editable_network_state(row.state))
                                    .then_some("This container’s current state prevents disconnecting it.")
                            });
                            let (label, color) = if row.state == "running" { ("● Running", p.success) } else { (row.state, p.text_muted) };
                            ui.push_id(row.id, |ui| detail_card(ui, |ui| {
                                let centered = egui::Layout::left_to_right(egui::Align::Center);
                                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), row_height), centered, |ui| {
                                    page::table_label(ui, name_width, egui::Label::new(RichText::new(row.name).strong())).on_hover_text(row.name);
                                    ui.allocate_ui_with_layout(egui::vec2(status_width, row_height), centered, |ui| {
                                        ui.set_min_width(status_width);
                                        chip(ui, label, color);
                                    });
                                    ui.allocate_ui_with_layout(egui::vec2(ip_width, row_height), centered, |ui| {
                                        ui.set_min_width(ip_width);
                                        if let Some(address) = addresses.as_deref().filter(|address| !address.is_empty()) {
                                            ui.spacing_mut().button_padding.x = 3.0;
                                            ui.spacing_mut().item_spacing.x = 3.0;
                                            page::table_label(ui, ip_width - 24.0, egui::Label::new(
                                                RichText::new(address).monospace().color(p.text_secondary),
                                            )).on_hover_text(address);
                                            if ui.add(page::focus_button(egui::Button::new(crate::lucide::COPY).frame(false)))
                                                .on_hover_text("Copy IP address").clicked() {
                                                ui.ctx().copy_text(address.to_owned());
                                            }
                                        } else {
                                            let fallback = if row.endpoint.is_none() { "Configured attachment" } else { "—" };
                                            page::cell(ui, fallback, ip_width, p.text_muted);
                                        }
                                    });
                                    ui.spacing_mut().button_padding.x = 6.0;
                                    let disconnect = if full_actions { format!("{}  Disconnect", crate::lucide::LINK) } else { crate::lucide::LINK.into() };
                                    if ui.add_enabled(reason.is_none(), page::focus_button(egui::Button::new(disconnect)))
                                        .on_hover_text("Disconnect container")
                                        .on_disabled_hover_text(reason.unwrap_or_default()).clicked() {
                                        action = Some(Action::Disconnect {
                                            network: network.clone(),
                                            container: (row.id.into(), row.name.into()),
                                        });
                                    }
                                    let view = if full_actions { format!("View  {}", crate::lucide::CHEVRON_RIGHT) } else { crate::lucide::CHEVRON_RIGHT.into() };
                                    if super::super::valid_container_id(row.id)
                                        && ui.add_enabled(!blocked, page::focus_button(egui::Button::new(view)))
                                            .on_hover_text("View container")
                                            .on_disabled_hover_text("Wait for a verified network inventory.").clicked() {
                                        focus = Some(row.id.into());
                                    }
                                });
                            }));
                        }
                    });
                });
        });
        (action, focus)
    }
}
