//! Draw the selected network and its attachment details.

use super::{
    view::{compose, subnet_text},
    *,
};
use crate::docker::ui_kit::{copy_value, detail_card, removal_notice};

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
                        detail_card(&mut columns[0], |ui| {
                            ui.colored_label(p.text_muted, "Driver");
                            ui.strong(&network.driver);
                        });
                        detail_card(&mut columns[1], |ui| {
                            ui.colored_label(p.text_muted, "Scope");
                            ui.strong(scope);
                        });
                    });
                    ui.columns(2, |columns| {
                        detail_card(&mut columns[0], |ui| {
                            ui.colored_label(p.text_muted, "Subnet");
                            let subnet = subnet_text(network);
                            ui.add(egui::Label::new(RichText::new(&subnet).monospace().strong()).truncate()).on_hover_text(&subnet);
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
                                        ui.colored_label(p.text_muted, format!("{in_use} of {capacity} addresses in use"));
                                    }
                                }
                            }
                        });
                        detail_card(&mut columns[1], |ui| {
                            ui.colored_label(p.text_muted, "Gateway");
                            if gateways.is_empty() {
                                ui.label("—");
                            } else {
                                copy_value(ui, &gateways, "Copy gateway");
                                if network.driver == "bridge" {
                                    ui.colored_label(p.text_muted, "Docker host side of the bridge");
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
                    let wide = ui.available_width() >= 545.0;
                    if wide && !attached.is_empty() {
                        let widths = attachment_widths(ui.available_width() - 20.0);
                        ui.horizontal(|ui| {
                            ui.add_space(10.0);
                            for (label, width) in ["Container", "Status", "IP address"].into_iter().zip(widths) {
                                page::cell(ui, label, width, p.text_muted);
                            }
                        });
                    }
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
                            let address = |ui: &mut Ui| {
                                if let Some(address) = addresses.as_deref().filter(|address| !address.is_empty()) {
                                    copy_value(ui, address, "Copy IP address");
                                } else {
                                    ui.colored_label(p.text_muted, if row.endpoint.is_none() { "Configured attachment" } else { "—" });
                                }
                            };
                            let mut buttons = |ui: &mut Ui| {
                                if ui.add_enabled(reason.is_none(), page::focus_button(egui::Button::new(format!("{}  Disconnect", crate::lucide::LINK))))
                                    .on_disabled_hover_text(reason.unwrap_or_default()).clicked()
                                {
                                    action = Some(Action::Disconnect {
                                        network: network.clone(),
                                        container: (row.id.into(), row.name.into()),
                                    });
                                }
                                if super::super::valid_container_id(row.id)
                                    && ui.add_enabled(!blocked, page::focus_button(egui::Button::new(format!("View  {}", crate::lucide::CHEVRON_RIGHT))))
                                        .on_disabled_hover_text("Wait for a verified network inventory.").clicked()
                                {
                                    focus = Some(row.id.into());
                                }
                            };
                            if wide {
                                let [name, status, ip] = attachment_widths(ui.available_width());
                                ui.horizontal(|ui| {
                                    page::table_label(ui, name, egui::Label::new(RichText::new(row.name).strong())).on_hover_text(row.name);
                                    page::column(ui, status, 0.0, |ui| chip(ui, label, color));
                                    page::column(ui, ip, 0.0, address);
                                    buttons(ui);
                                });
                            } else {
                                ui.horizontal_wrapped(|ui| {
                                    ui.strong(row.name);
                                    chip(ui, label, color);
                                    buttons(ui);
                                });
                                address(ui);
                            }
                        }));
                    }
                });
        });
        (action, focus)
    }
}

fn attachment_widths(width: f32) -> [f32; 3] {
    let remaining = (width - 274.0).max(0.0);
    [remaining * 0.53, 80.0, remaining * 0.47]
}
