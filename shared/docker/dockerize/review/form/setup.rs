//! Show detected project settings and edit development or production options.

use super::*;

impl ProjectReview {
    pub(super) fn detected_setup(&mut self, ui: &mut Ui) -> bool {
        let p = page::theme(ui);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Detected setup");
            if self.facts.is_some() {
                crate::docker::ui_kit::chip(ui, "Read from package.json", p.text_muted);
            }
        });
        let mut changed = false;
        let facts = self.facts.as_ref();
        let can_opt_in_without_lock =
            facts.is_some_and(|f| f.lock == LockStatus::Unlocked && f.manual_reason.is_none());
        // Keep the first three fields aligned as a group, with a stacked layout at narrow widths.
        field_row(ui, 3, 410.0, |index, ui| match index {
            0 => {
                field_label(ui, "Framework");
                ui.label(facts.map_or("Awaiting detection", |f| {
                    f.framework.unwrap_or("Unrecognized")
                }));
            }
            1 => {
                field_label(ui, "Lock file");
                match facts.map(|f| &f.lock) {
                    Some(LockStatus::Locked { manager, file }) => {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(*file);
                            if *manager == dockerize::PackageManager::Npm {
                                crate::docker::ui_kit::chip(ui, "npm ci", p.success);
                            }
                        });
                    }
                    Some(LockStatus::Unlocked) => {
                        ui.label("No lockfile");
                    }
                    Some(LockStatus::Conflicting) => {
                        ui.label("Conflicting lockfiles");
                    }
                    None => {
                        ui.label("Awaiting detection");
                    }
                }
            }
            _ => {
                field_label(ui, "Node version");
                changed |= text_field(ui, &mut self.node, "");
                if let Some(range) = facts.and_then(|f| f.node.as_deref()) {
                    field_label(ui, &format!("engines.node  {range}"));
                }
            }
        });
        if self.production {
            field_row(ui, 3, 410.0, |index, ui| match index {
                0 => {
                    field_label(ui, "Build command");
                    if let Some(command) = facts.and_then(|f| f.build_script.as_deref()) {
                        ui.monospace("npm run build").on_hover_text(command);
                    } else {
                        ui.label("—");
                    }
                }
                1 => {
                    field_label(ui, "Output folder");
                    changed |= text_field(ui, &mut self.output, "Detected output folder");
                }
                _ => {
                    field_label(ui, "Container port");
                    ui.label("80");
                }
            });
        } else {
            let port = |ui: &mut Ui, review: &mut Self| {
                field_label(ui, "Vite port");
                let changed = port_field(ui, &mut review.container_port);
                if changed {
                    review.startup = dev_command_json(review.container_port);
                }
                changed
            };
            let command = |ui: &mut Ui, review: &mut Self| {
                ui.horizontal_wrapped(|ui| {
                    field_label(ui, "Startup command (JSON array)");
                    let (status, color) =
                        if serde_json::from_str::<Vec<String>>(&review.startup).is_ok() {
                            ("Valid JSON", p.success)
                        } else {
                            ("Invalid JSON array", p.warning)
                        };
                    crate::docker::ui_kit::chip(ui, status, color);
                });
                ui.add(
                    egui::TextEdit::multiline(&mut review.startup)
                        .code_editor()
                        .margin(egui::Margin::symmetric(8.0, 4.0))
                        .desired_rows(1)
                        .desired_width(f32::INFINITY),
                )
                .changed()
            };
            if ui.available_width() >= 460.0 {
                ui.horizontal_top(|ui| {
                    changed |= page::column(ui, 104.0, 0.0, |ui| port(ui, self));
                    changed |= page::column(ui, ui.available_width(), 0.0, |ui| command(ui, self));
                });
            } else {
                changed |= port(ui, self);
                changed |= command(ui, self);
            }
        }
        if can_opt_in_without_lock {
            ui.add_space(4.0);
            changed |= ui
                .checkbox(
                    &mut self.allow_unlocked,
                    "Allow npm install without a lockfile",
                )
                .changed();
            ui.colored_label(p.warning, templates::INSTALL_WARNING);
        }
        changed
    }
}
