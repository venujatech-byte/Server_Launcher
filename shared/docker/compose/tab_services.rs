//! Draws Compose services and reports status failures.

use super::review::{Review, Service};
use crate::docker::{containers::{cell, chip}, page};
use egui::Ui;

pub(super) fn render(ui: &mut Ui, review: &Review) {
    if let Some(error) = &review.status_error {
        ui.colored_label(page::theme(ui).warning, error);
    }
    if review.services.is_empty() {
        ui.label("The config has no available service definitions.");
    } else {
        service_rows(ui, &review.services);
    }
}

fn service_rows(ui: &mut Ui, services: &[Service]) {
    let width = (ui.available_width() - 30.0).max(0.0);
    let inline_ports = width >= 360.0;
    let widths = if inline_ports {
        [width * 0.19, width * 0.24, width * 0.24, width * 0.33]
    } else {
        [width * 0.28, width * 0.34, width * 0.38, 0.0]
    };
    let columns = [("SERVICE", widths[0]), ("IMAGE", widths[1]), ("STATUS", widths[2]), ("PORTS", widths[3])];
    page::table_header(ui, &columns[..if inline_ports { 4 } else { 3 }]);
    let mut warn_exposure = false;
    for (index, service) in services.iter().enumerate() {
        let fill = if index % 2 == 0 {
            page::theme(ui).bg_subtle
        } else {
            page::theme(ui).bg_card
        };
        egui::Frame::none()
            .fill(fill)
            .rounding(7.0)
            .inner_margin(6.0)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    cell(ui, &service.name, widths[0], page::theme(ui).text_primary);
                    cell(ui, &service.source, widths[1], page::theme(ui).text_primary);
                    let status = service.status.as_deref().unwrap_or("Unavailable");
                    page::column(ui, widths[2], 20.0,
                        |ui| {
                            let color = if status.starts_with("Running") {
                                page::theme(ui).success
                            } else {
                                page::theme(ui).text_muted
                            };
                            chip(ui, status, color);
                        },
                    );
                    if inline_ports {
                        let ports = service.ports.iter().map(|port| port.label.as_str()).collect::<Vec<_>>().join(", ");
                        cell(
                            ui, if ports.is_empty() { "—" } else { &ports }, widths[3], page::theme(ui).text_secondary,
                        );
                    }
                });
                for port in &service.ports {
                    if inline_ports && port.public == Some(false) {
                        continue;
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(&port.label);
                        let warning = match port.public {
                            Some(true) => Some("Public"),
                            Some(false) => None,
                            None => Some("Exposure unknown"),
                        };
                        if let Some(label) = warning {
                            warn_exposure = true;
                            chip(ui, label, page::theme(ui).warning);
                        }
                    });
                }
            });
    }
    if warn_exposure {
        ui.colored_label(
            page::theme(ui).warning,
            "Published ports can bypass host firewall rules.",
        );
    }
}
