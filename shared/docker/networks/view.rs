//! Render the network list and its responsive columns.

use super::*;

fn columns(available: f32, spacing: f32) -> [(&'static str, f32); 5] {
    // Reserve room for the row margins and scroll bar.
    let width = (available - 26.0).max(0.0);
    let (driver, subnet) = if width >= 440.0 {
        (65.0, 115.0)
    } else {
        (0.0, 0.0)
    };
    let badge = if width >= 225.0 { 60.0 } else { 0.0 };
    let count = 84.0_f32.min(width / 3.0);
    let reserved = [driver, subnet, count, badge]
        .into_iter()
        .filter(|width| *width > 0.0)
        .map(|width| width + spacing)
        .sum::<f32>();
    [
        ("NETWORK", (width - reserved).max(0.0)),
        ("DRIVER", driver),
        ("SUBNET", subnet),
        ("CONTAINERS", count),
        ("", badge),
    ]
}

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
            let columns = columns(ui.available_width(), ui.spacing().item_spacing.x);
            let [(_, name_width), (_, driver), (_, subnet), (_, count), (_, badge)] = columns;
            let headers: Vec<_> = columns
                .into_iter()
                .filter(|(label, width)| !label.is_empty() && *width > 0.0)
                .collect();
            page::table_header(ui, &headers);
            self.visible.update(
                &self.search,
                self.filter,
                &inventory.networks,
                |network, filter, query| {
                    let matches_filter = match filter {
                        Filter::All => true,
                        Filter::System => network.system(),
                        Filter::Compose => compose(network).is_some(),
                    };
                    matches_filter && network.name.to_lowercase().contains(query)
                },
            );
            if self.visible.rows.is_empty() {
                ui.label("No networks match these filters.");
                return;
            }
            let row_content = ui.spacing().interact_size.y.max(20.0);
            egui::ScrollArea::vertical()
                .id_salt("docker-network-list")
                .max_height(ui.available_height())
                .show_rows(
                    ui,
                    row_content + 8.0,
                    self.visible.rows.len(),
                    |ui, range| {
                        for index in range {
                            let network = &inventory.networks[self.visible.rows[index]];
                            let selected = self.selected.as_deref() == Some(&network.id);
                            if page::table_row(
                                ui,
                                &network.id,
                                &network.name,
                                index,
                                selected,
                                true,
                                row_content,
                                |ui| {
                                    page::table_label(
                                        ui,
                                        name_width,
                                        egui::Label::new(
                                            RichText::new(&network.name)
                                                .strong()
                                                .color(page::theme(ui).text_primary),
                                        ),
                                    )
                                    .on_hover_text(&network.name);
                                    if driver > 0.0 {
                                        cell(
                                            ui,
                                            &network.driver,
                                            driver,
                                            page::theme(ui).text_primary,
                                        );
                                    }
                                    if subnet > 0.0 {
                                        cell(
                                            ui,
                                            &subnet_text(network),
                                            subnet,
                                            page::theme(ui).text_primary,
                                        );
                                    }
                                    let attachments = inventory
                                        .counts
                                        .get(&network.id)
                                        .map_or_else(|| "Unknown".to_owned(), usize::to_string);
                                    cell(ui, &attachments, count, page::theme(ui).text_primary);
                                    if badge > 0.0 && network.system() {
                                        page::column(ui, badge, 20.0, |ui| {
                                            chip(ui, "System", page::theme(ui).text_muted);
                                        });
                                    }
                                },
                            ) {
                                selection = Some(network.id.clone());
                            }
                        }
                    },
                );
        });
        selection
    }
}

#[cfg(test)]
#[test]
fn narrow_columns_reserve_space_for_names_and_counts() {
    for available in [160.0, 220.0, 251.0, 280.0, 465.0, 466.0, 600.0] {
        let columns = columns(available, 8.0);
        let used = columns.iter().filter(|(_, width)| *width > 0.0).count();
        let width = columns.iter().map(|(_, width)| width).sum::<f32>();
        assert!(width + (used - 1) as f32 * 8.0 + 26.0 <= available + 0.01);
        assert!(columns[0].1 >= 72.0);
        assert!(columns[3].1 >= 40.0);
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
