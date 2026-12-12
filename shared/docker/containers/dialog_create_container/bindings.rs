//! Port publishing and engine-host bind mount controls.

use super::{fields::field, Create};
use crate::docker::{
    containers::create_backend::{Mount, Port},
    page,
    ui_kit::{chip, detail_card, form_section, form_segments},
};
use egui::Ui;

impl Create {
    pub(super) fn published_ports(&mut self, ui: &mut Ui) {
        let p = page::theme(ui);
        form_section(ui, |ui| {
            if binding_header(
                ui,
                "Published ports",
                "Add port",
                self.ports.len(),
                &mut self.port_index,
            ) {
                self.port_index = self.ports.len();
                self.ports.push(Port::new());
            }
            let Some(port) = self.ports.get_mut(self.port_index) else {
                ui.colored_label(p.text_muted, "No published ports.");
                return;
            };
            let mut remove = false;
            ui.push_id(("port", self.port_index), |ui| {
                let field_names = ["Host IP", "Host port", "Container port"];
                let hints = ["127.0.0.1", "8080", "80"];
                let values = [&mut port.bind, &mut port.host, &mut port.container];
                if ui.available_width() >= 420.0 {
                    let controls_width = 111.0;
                    let fields_width = ui.available_width()
                        - controls_width
                        - 4.0 * ui.spacing().item_spacing.x
                        - 13.0;
                    ui.horizontal_top(|ui| {
                        for (index, value) in values.into_iter().enumerate() {
                            if index == 2 {
                                page::column(ui, 13.0, 0.0, |ui| {
                                    ui.add_space(
                                        ui.text_style_height(&egui::TextStyle::Body)
                                            + ui.spacing().item_spacing.y,
                                    );
                                    ui.label("→");
                                });
                            }
                            let width = fields_width * if index == 0 { 0.38 } else { 0.31 };
                            page::column(ui, width, 0.0, |ui| {
                                field(ui, field_names[index], hints[index], value)
                            });
                        }
                        page::column(ui, controls_width, 0.0, |ui| {
                            ui.colored_label(p.text_muted, "Protocol");
                            remove = port_controls(ui, &mut port.udp);
                        });
                    });
                } else {
                    ui.columns(3, |columns| {
                        for (index, value) in values.into_iter().enumerate() {
                            field(&mut columns[index], field_names[index], hints[index], value);
                        }
                    });
                    remove = port_controls(ui, &mut port.udp);
                }
                if let Ok(address) = port.address() {
                    ui.horizontal_wrapped(|ui| {
                        if address.is_loopback() {
                            chip(ui, "Local only", p.success);
                            ui.colored_label(
                                p.text_muted,
                                "Only the Docker host can reach this binding.",
                            );
                        } else {
                            chip(ui, "Public", p.warning);
                            ui.colored_label(
                                p.warning,
                                "Published ports can bypass host firewall rules.",
                            );
                        }
                    });
                }
            });
            if remove {
                self.ports.remove(self.port_index);
                self.port_index = self.port_index.min(self.ports.len().saturating_sub(1));
            }
        });
    }

    pub(super) fn bind_mounts(&mut self, ui: &mut Ui) {
        let p = page::theme(ui);
        form_section(ui, |ui| {
            if binding_header(
                ui,
                "Bind mounts",
                "Add mount",
                self.mounts.len(),
                &mut self.mount_index,
            ) {
                self.mount_index = self.mounts.len();
                self.mounts.push(Mount::default());
            }
            let Some(mount) = self.mounts.get_mut(self.mount_index) else {
                detail_card(ui, |ui| {
                    ui.colored_label(p.text_muted, "No bind mounts. Files in the container’s writable layer are lost when it is removed.");
                });
                return;
            };
            let mut remove = false;
            ui.push_id(("mount", self.mount_index), |ui| {
                ui.columns(2, |columns| {
                    field(
                        &mut columns[0],
                        "Engine-host path",
                        "/srv/data",
                        &mut mount.source,
                    );
                    field(
                        &mut columns[1],
                        "Container path",
                        "/data",
                        &mut mount.destination,
                    );
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut mount.read_only, "Read-only");
                    remove = ui
                        .button(crate::lucide::X)
                        .on_hover_text("Remove this bind mount")
                        .clicked();
                });
            });
            if remove {
                self.mounts.remove(self.mount_index);
                self.mount_index = self.mount_index.min(self.mounts.len().saturating_sub(1));
            }
        });
    }
}

fn port_controls(ui: &mut Ui, udp: &mut bool) -> bool {
    ui.horizontal(|ui| {
        ui.spacing_mut().button_padding.x = 6.0;
        page::column(ui, 75.0, 0.0, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            form_segments(ui, udp, &[(false, "tcp"), (true, "udp")]);
        });
        ui.button(crate::lucide::X)
            .on_hover_text("Remove this port")
            .clicked()
    })
    .inner
}

fn binding_header(ui: &mut Ui, title: &str, add: &str, count: usize, index: &mut usize) -> bool {
    let mut add_clicked = false;
    ui.horizontal_wrapped(|ui| {
        ui.strong(title);
        if count > 1 {
            egui::ComboBox::from_id_salt(title)
                .width(54.0)
                .selected_text(format!("{} / {count}", *index + 1))
                .show_ui(ui, |ui| {
                    for item in 0..count {
                        ui.selectable_value(index, item, (item + 1).to_string());
                    }
                });
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let label = format!("{}  {add}", crate::lucide::PLUS);
            add_clicked = ui
                .add(page::focus_button(egui::Button::new(label)))
                .clicked();
        });
    });
    add_clicked
}
