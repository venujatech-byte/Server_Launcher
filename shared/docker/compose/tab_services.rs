//! Draw Compose service totals, status, and published ports.

use super::review::{Port, Review, Service};
use crate::docker::{containers::chip, page, ui_kit::detail_card};
use egui::{RichText, Ui};

pub(super) fn render(ui: &mut Ui, review: &Review) {
    if let Some(error) = &review.status_error {
        ui.colored_label(page::theme(ui).warning, error);
    }
    if review.services.is_empty() {
        ui.label("The config has no available service definitions.");
        return;
    }
    summary(ui, review);
    service_rows(ui, &review.services);
}

fn summary(ui: &mut Ui, review: &Review) {
    let p = page::theme(ui);
    let services = &review.services;
    let names = services
        .iter()
        .map(|service| service.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let ports = services
        .iter()
        .flat_map(|service| &service.ports)
        .collect::<Vec<_>>();
    let port_note = if ports.iter().any(|port| port.public == Some(true)) {
        "Public binding"
    } else if ports.iter().any(|port| port.public.is_none()) {
        "Exposure unknown"
    } else if ports.is_empty() {
        "No mappings"
    } else {
        "Loopback only"
    };
    let counts = review.container_counts();
    let running = counts.map_or("—".to_owned(), |(running, total)| {
        format!("{running} of {total}")
    });
    let metrics = [
        ("Services", services.len().to_string(), names.as_str()),
        (
            "Running",
            running,
            if counts.is_none() {
                "Status unavailable"
            } else {
                ""
            },
        ),
        ("Published ports", ports.len().to_string(), port_note),
    ];
    let columns = if ui.available_width() >= 300.0 { 3 } else { 1 };
    for row in metrics.chunks(columns) {
        ui.columns(row.len(), |columns| {
            for (column, (label, value, note)) in columns.iter_mut().zip(row) {
                detail_card(column, |ui| {
                    ui.set_min_height(52.0);
                    ui.add(
                        egui::Label::new(RichText::new(*label).small().color(p.text_muted))
                            .truncate(),
                    )
                    .on_hover_text(*label);
                    ui.label(RichText::new(value).strong());
                    if *label == "Running" {
                        if let Some((running, total)) = counts.filter(|&(_, total)| total > 0) {
                            let (track, _) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 3.0),
                                egui::Sense::hover(),
                            );
                            ui.painter().rect_filled(track, 2.0, p.bg_button);
                            let mut fill = track;
                            fill.set_width(track.width() * running as f32 / total as f32);
                            ui.painter().rect_filled(fill, 2.0, p.success);
                        }
                    }
                    if !note.is_empty() {
                        ui.add(
                            egui::Label::new(RichText::new(*note).small().color(p.text_muted))
                                .truncate(),
                        )
                        .on_hover_text(*note);
                    }
                });
            }
        });
    }
}

fn service_rows(ui: &mut Ui, services: &[Service]) {
    let p = page::theme(ui);
    let width = (ui.available_width() - 52.0).max(0.0);
    let inline_ports = width >= 330.0;
    let widths = if inline_ports {
        [width * 0.19, width * 0.28, width * 0.25, width * 0.28]
    } else {
        [width * 0.30, width * 0.34, width * 0.36, 0.0]
    };
    let columns = [
        ("Service", widths[0]),
        ("Image", widths[1]),
        ("Status", widths[2]),
        ("Ports", widths[3]),
    ];
    page::table_header(ui, &columns[..if inline_ports { 4 } else { 3 }]);

    for service in services {
        ui.push_id(&service.name, |ui| {
            egui::Frame::none()
                .fill(p.bg_subtle)
                .rounding(10.0)
                .inner_margin(6.0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        page::table_label(
                            ui,
                            widths[0],
                            egui::Label::new(RichText::new(&service.name).strong()),
                        )
                        .on_hover_text(&service.name);
                        page::cell(ui, &service.source, widths[1], p.text_primary);
                        let (status, color) = match service.status {
                            None => ("Unavailable".into(), p.text_muted),
                            Some((0, 0)) => ("Not created".into(), p.text_muted),
                            Some((0, total)) => (format!("○ Stopped 0/{total}"), p.text_muted),
                            Some((running, total)) => (
                                format!("● Running {running}/{total}"),
                                if running == total {
                                    p.success
                                } else {
                                    p.warning
                                },
                            ),
                        };
                        page::column(ui, widths[2], 0.0, |ui| chip(ui, &status, color));
                        if inline_ports {
                            page::column(ui, widths[3], 0.0, |ui| port_rows(ui, &service.ports));
                        }
                        crate::docker::ui_kit::row_menu(ui, |ui| {
                            if ui.button("Copy service name").clicked() {
                                ui.ctx().copy_text(service.name.clone());
                                ui.close_menu();
                            }
                            if !service.ports.is_empty()
                                && ui.button("Copy port mappings").clicked()
                            {
                                ui.ctx().copy_text(
                                    service
                                        .ports
                                        .iter()
                                        .map(|port| port.label.as_str())
                                        .collect::<Vec<_>>()
                                        .join("\n"),
                                );
                                ui.close_menu();
                            }
                        });
                    });
                    if !inline_ports && !service.ports.is_empty() {
                        port_rows(ui, &service.ports);
                    }
                });
        });
    }
    if services
        .iter()
        .flat_map(|service| &service.ports)
        .any(|port| port.public != Some(false))
    {
        ui.colored_label(p.warning, "Published ports can bypass host firewall rules.");
    }
}

fn port_rows(ui: &mut Ui, ports: &[Port]) {
    let p = page::theme(ui);
    if ports.is_empty() {
        ui.colored_label(p.text_muted, "—");
    }
    for port in ports {
        let caption = if port.public == Some(false) && !port.label.starts_with("Dynamic") {
            port.label
                .rsplit_once(" → ")
                .and_then(|(host, container)| {
                    host.rsplit_once(':')
                        .map(|(_, port)| format!("{port} → {container}"))
                })
                .unwrap_or_else(|| port.label.clone())
        } else {
            port.label.clone()
        };
        ui.add(egui::Label::new(RichText::new(caption).monospace()).truncate())
            .on_hover_text(&port.label);
        let (label, color) = match port.public {
            Some(false) => ("Loopback only", p.text_muted),
            Some(true) => ("Public", p.warning),
            None => ("Exposure unknown", p.warning),
        };
        ui.label(RichText::new(label).small().color(color));
    }
}
