//! Draw the selected volume and its attachment details.

use super::*;

impl Volumes {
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
