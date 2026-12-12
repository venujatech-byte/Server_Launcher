//! Image, name, environment, resource, and restart settings.

use super::Create;
use crate::docker::{
    containers::create_backend::{installed_images, Restart},
    page,
    ui_kit::{chip, form_section, form_segments, requests::Read, text_input},
    Engine,
};
use egui::{RichText, Ui};

impl Create {
    pub(super) fn identity(&mut self, ui: &mut Ui, engine: &Engine, stale: bool) {
        let p = page::theme(ui);
        form_section(ui, |ui| {
            ui.columns(2, |columns| {
                let image = &mut columns[0];
                image.colored_label(p.text_muted, "Image");
                if let Some(label) = &self.image_label {
                    image
                        .add(egui::Label::new(RichText::new(label).monospace()).truncate())
                        .on_hover_text(&self.image);
                } else {
                    input_surface(image, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            let picker_width = 2.0 * ui.spacing().button_padding.x
                                + ui.spacing().icon_width
                                + ui.spacing().icon_spacing;
                            let width =
                                (ui.available_width() - picker_width - ui.spacing().item_spacing.x)
                                    .max(0.0);
                            ui.add_sized(
                                [width, ui.spacing().interact_size.y],
                                text_input(
                                    ui,
                                    egui::TextEdit::singleline(&mut self.image)
                                        .font(egui::TextStyle::Monospace),
                                    "nginx:latest",
                                )
                                .frame(false)
                                .desired_width(f32::INFINITY),
                            );
                            let widgets = &mut ui.visuals_mut().widgets;
                            widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
                            widgets.hovered.rounding = egui::Rounding::same(8.0);
                            egui::ComboBox::from_id_salt("create-installed-images")
                                .width(picker_width)
                                .selected_text("")
                                .show_ui(ui, |ui| {
                                    if self.images.is_none()
                                        && self.image_request.is_none()
                                        && !stale
                                    {
                                        self.image_request =
                                            Some(Read::start(ui, engine, installed_images));
                                    }
                                    match &self.images {
                                        Some(Ok(images)) if !images.is_empty() => {
                                            for image in images {
                                                ui.selectable_value(
                                                    &mut self.image,
                                                    image.clone(),
                                                    image,
                                                );
                                            }
                                        }
                                        Some(Ok(_)) => {
                                            ui.label("No tagged images on this engine.");
                                        }
                                        Some(Err(error)) => {
                                            ui.label("Could not list images. Enter a reference.")
                                                .on_hover_text(error);
                                            if ui.button("Retry").clicked() {
                                                self.images = None;
                                            }
                                        }
                                        None => {
                                            ui.label(if stale {
                                                "Waiting for the engine."
                                            } else {
                                                "Loading images…"
                                            });
                                        }
                                    }
                                })
                                .response
                                .on_hover_text("Choose an installed image");
                        });
                    });
                }
                field(&mut columns[1], "Name", "my-container", &mut self.name);
            })
        });
    }

    pub(super) fn environment_editor(&mut self, ui: &mut Ui) {
        let p = page::theme(ui);
        form_section(ui, |ui| {
            ui.strong("Environment");
            egui::ScrollArea::vertical()
                .id_salt("create-env-input")
                .max_height(62.0)
                .show(ui, |ui| {
                    input_surface(ui, |ui| {
                        let mut edit = text_input(
                            ui,
                            egui::TextEdit::multiline(&mut *self.environment).code_editor(),
                            "NAME=value",
                        )
                        .frame(false)
                        .vertical_align(egui::Align::Min)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .show(ui);
                        edit.state.clear_undoer();
                        edit.state.store(ui.ctx(), edit.response.id);
                    });
                });
            ui.horizontal_wrapped(|ui| {
                chip(ui, "Visible", p.warning);
                ui.colored_label(
                    p.text_muted,
                    "Engine users with inspect access can read these values.",
                );
            });
        });
    }

    pub(super) fn resources(&mut self, ui: &mut Ui) {
        form_section(ui, |ui| {
            ui.strong("Resources and restart");
            ui.columns(2, |columns| {
                field(
                    &mut columns[0],
                    "CPU limit (cores)",
                    "Optional",
                    &mut self.cpus,
                );
                field(
                    &mut columns[1],
                    "Memory limit (MiB)",
                    "Optional",
                    &mut self.memory_mib,
                );
            });
            ui.colored_label(page::theme(ui).text_muted, "Restart policy");
            form_segments(
                ui,
                &mut self.restart,
                &[
                    (Restart::No, "No"),
                    (Restart::OnFailure, "On failure"),
                    (Restart::Always, "Always"),
                    (Restart::UnlessStopped, "Unless stopped"),
                ],
            );
        });
    }
}

fn input_surface(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
    egui::Frame::none()
        .fill(page::theme(ui).bg_input)
        .rounding(8.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            draw(ui);
        });
}

pub(super) fn field(ui: &mut Ui, label: &str, hint: &str, value: &mut String) {
    ui.colored_label(page::theme(ui).text_muted, label);
    input_surface(ui, |ui| {
        ui.add(
            text_input(
                ui,
                egui::TextEdit::singleline(value).font(egui::TextStyle::Monospace),
                hint,
            )
            .frame(false)
            .desired_width(f32::INFINITY),
        );
    });
}
