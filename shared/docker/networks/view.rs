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
}

pub(super) fn compose(network: &Network) -> Option<&str> {
    network
        .compose
        .as_deref()
        .filter(|project| !project.is_empty())
}

pub(super) fn subnet_text(network: &Network) -> String {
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
