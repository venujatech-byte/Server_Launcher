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

    pub(super) fn details(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        engine_name: &str,
        blocked: bool,
    ) -> Option<String> {
        let mut focus = None;
        page::panel(ui, |ui| {
            let Some(name) = self.selected.clone() else {
                ui.label("Select a volume to inspect it.");
                return;
            };
            let p = page::theme(ui);
            ui.horizontal_wrapped(|ui| {
                ui.heading(&name);
                if let Some(Ok(details)) = &self.inspected {
                    if details.attachments.is_empty() {
                        chip(ui, "Unused", p.text_muted);
                    } else {
                        chip(ui, "In use", p.success);
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!blocked && self.inspecting.is_none(), egui::Button::new("Inspect"))
                    .on_disabled_hover_text(if blocked {
                        "Wait for the engine connection and any volume job to finish."
                    } else {
                        "Volume inspection is running."
                    })
                    .clicked()
                {
                    self.select(ui, engine, name.clone());
                }
                let verified = self
                    .inspected
                    .as_ref()
                    .and_then(|result| result.as_ref().ok());
                let reason = if blocked {
                    Some("Wait for the engine connection and any volume job to finish.")
                } else if self.inspecting.is_some()
                    || self.list_error.is_some()
                    || verified.is_none()
                {
                    Some("Verify volume details and attachments before removing it.")
                } else if verified.is_some_and(|inspection| !inspection.attachments.is_empty()) {
                    Some("Attached containers must be removed before the volume can be removed.")
                } else {
                    None
                };
                if ui
                    .add_enabled(
                        reason.is_none(),
                        egui::Button::new("Remove").fill(page::theme(ui).danger_subtle),
                    )
                    .on_disabled_hover_text(reason.unwrap_or_default())
                    .clicked()
                {
                    if let Some(inspection) = verified {
                        self.form = Some(Form::Remove(inspection.volume.clone()));
                        self.form_error = None;
                    }
                }
            });
            egui::ScrollArea::vertical()
                .id_salt("docker-volume-details")
                .max_height(ui.available_height())
                .show(ui, |ui| match &self.inspected {
                    Some(Ok(inspection)) => {
                        let volume = &inspection.volume;
                        let size = volume
                            .size
                            .and_then(|size| u64::try_from(size).ok())
                            .map(crate::apps::actions::format_bytes);
                        let values = [
                            ("Driver", Some(volume.driver.as_str())),
                            ("Size", size.as_deref()),
                            ("Created", volume.created.as_deref()),
                            ("Compose project", volume.compose.as_deref()),
                        ];
                        for row in values.chunks_exact(2) {
                            ui.columns(2, |columns| {
                                for (column, &(label, value)) in columns.iter_mut().zip(row) {
                                    tile(column, label, value.filter(|value| !value.is_empty()).unwrap_or("—"));
                                }
                            });
                        }
                        if let Some(scope) = volume.scope.as_deref() {
                            ui.label(RichText::new(format!("Scope · {scope}")).small().color(page::theme(ui).text_muted));
                        }
                        tile(
                            ui,
                            &format!("Mountpoint on {engine_name}"),
                            volume
                                .mountpoint
                                .as_deref()
                                .filter(|value| !value.is_empty())
                                .unwrap_or("Unavailable"),
                        );
                        ui.label(
                            RichText::new("Attached containers")
                                .strong()
                                .color(page::theme(ui).text_primary),
                        );
                        if inspection.attachments.is_empty() {
                            ui.label(RichText::new("No attached containers.").color(page::theme(ui).text_muted));
                        } else {
                            egui::Frame::none()
                                .fill(page::theme(ui).warning.gamma_multiply(0.15))
                                .rounding(8.0)
                                .inner_margin(8.0)
                                .show(ui, |ui| {
                                    ui.colored_label(
                                        page::theme(ui).warning,
                                        format!(
                                            "Removal is blocked while attached to {}.",
                                            attachment_names(&inspection.attachments)
                                        ),
                                    );
                                    ui.label(
                                        "Remove the attached containers first, or keep the volume.",
                                    );
                                });
                            for entry in &inspection.attachments {
                                ui.push_id((&entry.id, &entry.destination), |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(&entry.name).strong().color(page::theme(ui).text_primary),
                                        );
                                        chip(
                                            ui,
                                            &entry.state,
                                            if entry.state == "running" {
                                                page::theme(ui).success
                                            } else {
                                                page::theme(ui).text_muted
                                            },
                                        );
                                        if ui.add_enabled(!blocked, egui::Button::new("View container"))
                                            .on_disabled_hover_text("Wait for the engine connection and any volume job to finish.").clicked() {
                                            focus = Some(entry.id.clone());
                                        }
                                    });
                                    let mode = if entry.writable {
                                        "read-write"
                                    } else {
                                        "read-only"
                                    };
                                    ui.label(
                                        RichText::new(format!("{} · {mode}", entry.destination))
                                            .color(page::theme(ui).text_muted),
                                    );
                                });
                            }
                        }
                    }
                    Some(Err(error)) => {
                        ui.colored_label(page::theme(ui).danger, error);
                    }
                    None => {
                        ui.spinner();
                    }
                });
        });
        focus
    }

}
