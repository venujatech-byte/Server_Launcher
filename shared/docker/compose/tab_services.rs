//! Draw Compose service totals, status, and published ports.

use super::review::{Port, Review, Service};
use crate::docker::{
    page,
    ui_kit::{chip, detail_card},
};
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
    let table_width = ui.available_width().max(430.0);
    egui::ScrollArea::horizontal()
        .id_salt("compose-service-table")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_width(table_width);
            service_table(ui, services, table_width);
        });
    if services
        .iter()
        .flat_map(|service| &service.ports)
        .any(|port| port.public != Some(false))
    {
        ui.colored_label(p.warning, "Published ports can bypass host firewall rules.");
    }
}

fn service_table(ui: &mut Ui, services: &[Service], table_width: f32) {
    let p = page::theme(ui);
    let width = table_width - 54.0;
    let widths = [width * 0.19, width * 0.28, width * 0.25, width * 0.28];
    page::table_header(
        ui,
        &[
            ("Service", widths[0]),
            ("Image", widths[1]),
            ("Status", widths[2]),
            ("Ports", widths[3]),
        ],
    );
    let row_height = ui.spacing().interact_size.y;
    let badge_height = ui.text_style_height(&egui::TextStyle::Small) + 4.0;
    let centered = egui::Layout::left_to_right(egui::Align::Center);
    for service in services {
        ui.push_id(&service.name, |ui| {
            egui::Frame::none()
                .fill(p.bg_subtle)
                .rounding(10.0)
                .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), row_height),
                        centered,
                        |ui| {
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
                            ui.allocate_ui_with_layout(
                                egui::vec2(widths[2], badge_height),
                                centered,
                                |ui| {
                                    ui.set_min_width(widths[2]);
                                    chip(ui, &status, color);
                                },
                            );
                            let ports = service.ports.iter().map(port_caption).collect::<Vec<_>>();
                            let caption = if ports.is_empty() {
                                "—".to_owned()
                            } else {
                                ports.join(" · ")
                            };
                            page::table_label(
                                ui,
                                widths[3],
                                egui::Label::new(RichText::new(caption).monospace()),
                            )
                            .on_hover_text(ports.join("\n"));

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
                        },
                    );
                });
        });
    }
}

fn port_caption(port: &Port) -> String {
    let address = if port.public == Some(false) && !port.label.starts_with("Dynamic") {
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
    let exposure = match port.public {
        Some(false) => "Loopback only",
        Some(true) => "Public",
        None => "Exposure unknown",
    };
    format!("{address} · {exposure}")
}
