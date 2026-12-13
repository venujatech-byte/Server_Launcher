//! Draw the selected volume and its attachment details.

use super::*;
use crate::docker::ui_kit::{copy_value, detail_card, detail_fact, removal_notice, requests::Read};

impl Volumes {
    pub(super) fn details(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        engine_name: &str,
        blocked: bool,
    ) -> Option<String> {
        if let Some(result) = Read::poll(&mut self.measure) {
            self.measured = Some(result);
        }
        let mut focus = None;
        page::panel(ui, |ui| {
            let Some(name) = self.selected.clone() else {
                ui.label("Select a volume to inspect it.");
                return;
            };
            let p = page::theme(ui);
            let inspection = self
                .inspected
                .as_ref()
                .and_then(|result| result.as_ref().ok());
            let used = inspection.is_some_and(|entry| !entry.attachments.is_empty());
            let reason = if blocked {
                Some("Wait for the engine connection and any volume job to finish.")
            } else if self.inspecting.is_some() || self.list_error.is_some() || inspection.is_none()
            {
                Some("Verify volume details and attachments before removing it.")
            } else if used {
                Some("Attached containers must be removed before the volume can be removed.")
            } else {
                None
            };
            let mut refresh = false;
            let mut remove = false;
            page::detail_header(
                ui,
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::Label::new(RichText::new(&name).heading().strong()).truncate(),
                        )
                        .on_hover_text(&name);
                        if inspection.is_some() {
                            let (label, color) = if used {
                                ("● In use", p.info)
                            } else {
                                ("Unused", p.text_muted)
                            };
                            chip(ui, label, color);
                        }
                    });
                },
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let icon = if reason.is_some() {
                            crate::lucide::LOCK
                        } else {
                            crate::lucide::TRASH
                        };
                        remove = ui
                            .add_enabled(
                                reason.is_none(),
                                page::focus_button(
                                    egui::Button::new(format!("{icon}  Remove"))
                                        .fill(p.danger_subtle),
                                ),
                            )
                            .on_disabled_hover_text(reason.unwrap_or_default())
                            .clicked();
                        refresh = ui
                            .add_enabled(
                                !blocked && self.inspecting.is_none(),
                                page::focus_button(egui::Button::new(format!(
                                    "{}  Inspect",
                                    crate::lucide::EYE
                                ))),
                            )
                            .on_disabled_hover_text(
                                "Wait for the engine connection or the current inspection.",
                            )
                            .clicked();
                    });
                },
            );
            if remove {
                if let Some(inspection) = inspection {
                    self.form = Some(Form::Remove(inspection.volume.clone()));
                    self.form_error = None;
                }
            }
            if refresh {
                self.select(ui, engine, name.clone(), None);
            }
            let mut measure_clicked = false;
            egui::ScrollArea::vertical()
                .id_salt("docker-volume-details")
                .max_height(ui.available_height())
                .show(ui, |ui| match &self.inspected {
                    Some(Ok(inspection)) => {
                        let volume = &inspection.volume;
                        if used {
                            removal_notice(ui, &format!(
                                "Attached to {}. Remove the attached containers first to remove this volume.",
                                attachment_names(&inspection.attachments)
                            ));
                        }
                        let size = volume.size.and_then(|size| u64::try_from(size).ok()).map(|size| {
                            if size == 0 { "0 B".to_owned() } else { crate::apps::actions::format_bytes(size) }
                        });
                        let published_size = self.measured.as_ref().and_then(|result| result.as_ref().ok())
                            .map(|value| value.raw.as_str()).or(size.as_deref()).unwrap_or("Not measured");
                        ui.columns(2, |columns| {
                            detail_fact(&mut columns[0], "Driver", false, |ui| {
                                ui.horizontal(|ui| {
                                    let caption = volume.scope.as_ref().map(|scope| format!("Scope: {scope}"));
                                    let reserve = caption.as_deref().map_or(0.0, |caption| {
                                        ui.painter().layout_no_wrap(caption.to_owned(), egui::TextStyle::Small.resolve(ui.style()), p.text_muted).size().x
                                            + 12.0 + ui.spacing().item_spacing.x
                                    });
                                    let driver = RichText::new(&volume.driver).strong();
                                    ui.add_sized(
                                        [(ui.available_width() - reserve).max(0.0).min(
                                            ui.painter().layout_no_wrap(volume.driver.clone(), egui::TextStyle::Body.resolve(ui.style()), p.text_primary).size().x + 2.0
                                        ), ui.spacing().interact_size.y],
                                        egui::Label::new(driver).truncate(),
                                    ).on_hover_text(&volume.driver);
                                    if let Some(caption) = caption {
                                        chip(ui, &caption, p.text_muted);
                                    }
                                });
                            });
                            detail_fact(&mut columns[1], "Size", false, |ui| {
                                let label = if ui.available_width() >= 170.0 {
                                    format!("{}  Measure", crate::lucide::GAUGE)
                                } else {
                                    crate::lucide::GAUGE.into()
                                };
                                ui.allocate_ui_with_layout(
                                    egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                                    egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if self.measure.is_some() {
                                            ui.spinner();
                                        } else {
                                            measure_clicked = ui.add_enabled(!blocked && self.inspecting.is_none(), page::focus_button(egui::Button::new(label)))
                                                .on_hover_text("Measure the size reported by Docker")
                                                .on_disabled_hover_text("Wait for a verified volume and engine connection.").clicked();
                                        }
                                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                            ui.add(egui::Label::new(RichText::new(published_size).strong()).truncate()).on_hover_text(published_size);
                                        });
                                    },
                                );
                            });
                        });
                        ui.columns(2, |columns| {
                            detail_fact(&mut columns[0], "Created", false, |ui| {
                                let raw = volume.created.as_deref().unwrap_or("—");
                                let created = chrono::DateTime::parse_from_rfc3339(raw).ok()
                                    .or_else(|| chrono::DateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S %z %Z").ok())
                                    .map(|value| value.with_timezone(&chrono::Utc).format("%b %-d, %Y, %H:%M UTC").to_string());
                                ui.horizontal(|ui| {
                                    ui.add(egui::Label::new(created.as_deref().unwrap_or(raw)).truncate()).on_hover_text(raw);
                                });
                            });
                            detail_fact(&mut columns[1], "Compose project", false, |ui| {
                                ui.horizontal(|ui| {
                                    if let Some(project) = volume.compose.as_deref().filter(|project| !project.is_empty()) {
                                        chip(ui, project, p.info);
                                    } else {
                                        ui.label("—");
                                    }
                                });
                            });
                        });
                        if let Some(Err(error)) = &self.measured {
                            ui.colored_label(p.warning, error);
                        }
                        detail_card(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                let host = engine_name.split(" · ").next().unwrap_or(engine_name);
                                ui.colored_label(p.text_muted, format!("Mountpoint on {host}")).on_hover_text(engine_name);
                                if matches!(engine, Engine::Remote(_)) {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        chip(ui, "over SSH", p.text_muted);
                                    });
                                }
                            });
                            if let Some(path) = volume.mountpoint.as_deref().filter(|value| !value.is_empty()) {
                                copy_value(ui, path, "Copy mountpoint");
                            } else {
                                ui.label("Unavailable");
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.strong("Attached containers");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                chip(ui, &inspection.attachments.len().to_string(), p.text_muted);
                            });
                        });
                        if !used {
                            ui.colored_label(p.text_muted, "No attached containers.");
                        }
                        for entry in &inspection.attachments {
                            ui.push_id((&entry.id, &entry.destination), |ui| detail_card(ui, |ui| {
                                let mut view = |ui: &mut Ui| {
                                    if ui.add_enabled(!blocked, page::focus_button(egui::Button::new(format!("View container  {}", crate::lucide::CHEVRON_RIGHT))))
                                        .on_disabled_hover_text("Wait for the engine connection and any volume job to finish.").clicked() {
                                        focus = Some(entry.id.clone());
                                    }
                                };
                                let fields = |ui: &mut Ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.strong(&entry.name);
                                        let (state, color) = if entry.state == "running" { ("● Running", p.success) } else { (entry.state.as_str(), p.text_muted) };
                                        chip(ui, state, color);
                                    });
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new(&entry.destination).monospace().color(p.text_muted));
                                        chip(ui, if entry.writable { "read-write" } else { "read-only" }, p.text_muted);
                                    });
                                };
                                if ui.available_width() >= 370.0 {
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(ui.available_width(), ui.spacing().interact_size.y * 2.0),
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            view(ui);
                                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), fields);
                                        },
                                    );
                                } else {
                                    fields(ui);
                                    view(ui);
                                }
                            }));
                        }
                    }
                    Some(Err(error)) => { ui.colored_label(p.danger, error); }
                    None => { ui.spinner(); }
                });
            if measure_clicked {
                self.measure = Some(Read::start(ui, engine, move |engine, cancel| {
                    measure_size(&engine, &name, cancel)
                }));
            }
        });
        focus
    }
}
