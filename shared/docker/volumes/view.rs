//! Render the resource list, details, and attachment state.

use super::*;

impl Volumes {
    pub(super) fn list(&mut self, ui: &mut Ui, stale: bool) -> Option<String> {
        let mut chosen = None;
        page::panel(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                page::search(ui, &mut self.search, "Search volumes");
                page::filter(ui, &mut self.filter, Filter::All, "All");
                page::filter(ui, &mut self.filter, Filter::InUse, "In use");
                page::filter(ui, &mut self.filter, Filter::Unused, "Unused");
            });
            if let Some(error) = &self.list_error {
                ui.colored_label(page::theme(ui).danger, error);
            }
            let Some(inventory) = &self.current else {
                if self.pending.is_some() {
                    page::loading_rows(ui, "Loading volumes…");
                }
                return;
            };
            if let Err(error) = &inventory.attachments {
                ui.colored_label(page::theme(ui).warning, error);
            }
            if inventory.rows.is_empty() {
                ui.label("No volumes on this engine.");
                return;
            }
            let width = (ui.available_width() - 34.0).max(0.0);
            let name_width = width * 0.39;
            let driver_width = width * 0.19;
            let used_width = width - name_width - driver_width;
            page::table_header(ui, &[
                ("VOLUME", name_width),
                ("DRIVER", driver_width),
                ("USED BY", used_width),
            ]);
            let attachments = inventory.attachments.as_ref().ok();
            self.visible.update(&self.search, self.filter, &inventory.rows, |row, filter, query| {
                let attached = attachments.map(|index| index.get(&row.name).map_or(&[][..], Vec::as_slice));
                let matches_filter = match filter {
                    Filter::All => true,
                    Filter::InUse => attached.is_some_and(|items| !items.is_empty()),
                    Filter::Unused => attached.is_some_and(<[_]>::is_empty),
                };
                matches_filter && row.name.to_lowercase().contains(query)
            });
            if self.visible.rows.is_empty() {
                ui.label("No volumes match these filters.");
                return;
            }
            let row_content = ui.spacing().interact_size.y.max(20.0);
            egui::ScrollArea::vertical()
                .id_salt("docker-volume-list")
                .max_height(ui.available_height())
                .show_rows(ui, row_content + 8.0, self.visible.rows.len(), |ui, range| {
                    for visible in range {
                        let row = &inventory.rows[self.visible.rows[visible]];
                        let attached = attachments.map(|index| index.get(&row.name).map_or(&[][..], Vec::as_slice));
                        let selected = self.selected.as_deref() == Some(&row.name);
                        let color = if selected {
                            page::theme(ui).bg_card_active
                        } else if visible % 2 == 0 {
                            page::theme(ui).bg_subtle
                        } else {
                            page::theme(ui).bg_card
                        };
                        ui.push_id(&row.name, |ui| {
                            egui::Frame::none()
                                .fill(color)
                                .rounding(6.0)
                                .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.set_min_height(row_content);
                                    ui.horizontal(|ui| {
                                        let label = egui::Label::new(
                                            RichText::new(&row.name).strong().color(page::theme(ui).text_primary),
                                        )
                                        .truncate()
                                        .halign(egui::Align::Min)
                                        .sense(if stale { egui::Sense::hover() } else { egui::Sense::click() });
                                        if page::table_label(ui, name_width, label)
                                            .on_hover_text(if stale {
                                                "Wait for the engine connection to inspect this volume."
                                            } else {
                                                &row.name
                                            })
                                            .clicked()
                                        {
                                            chosen = Some(row.name.clone());
                                        }
                                        cell(ui, &row.driver, driver_width, page::theme(ui).text_primary);
                                        match attached {
                                            Some([]) => chip(ui, "Unused", page::theme(ui).text_muted),
                                            Some(items) => {
                                                let names = attachment_names(items);
                                                cell(ui, &names, used_width, page::theme(ui).success);
                                            }
                                            None => chip(ui, "Unknown", page::theme(ui).warning),
                                        }
                                    });
                                });
                        });
                    }
                });
        });
        chosen
    }
}
