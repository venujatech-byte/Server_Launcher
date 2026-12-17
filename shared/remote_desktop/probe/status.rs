fn show_status_hero(
    ui: &mut egui::Ui,
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
    p: &crate::theme::ThemePalette,
) {
    use super::setup::model::Readiness;
    let readiness = report.readiness(protocol);
    let (headline, dot_color) = status_line(readiness, p);
    let host = report.user.as_deref().unwrap_or("the host");

    let subtitle = match readiness {
        Readiness::Ready => format!("{} handshake succeeded on {host}", protocol_label(protocol)),
        _ => report.os_pretty_name.as_deref().unwrap_or_default().to_owned(),
    };

    let badge = match readiness {
        Readiness::Ready | Readiness::RunningSystemd | Readiness::RunningManual => "Running",
        Readiness::InstalledStopped => "Not running",
        Readiness::Failed => "Failed",
        Readiness::NotInstalled => "Not installed",
        Readiness::RunningNotReachable | Readiness::NotReachable => "Unreachable",
        Readiness::HandshakeSucceededUnconfirmed => "Handshake OK",
        Readiness::LimitedDetection | Readiness::Unknown => "Unconfirmed",
    };
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 36.0),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            egui::Frame::none()
                .fill(tonal_fill(p.bg_card, dot_color, 14.0))
                .rounding(Rounding::same(999.0))
                .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(format!("●  {badge}")).small().color(dot_color));
                });
            let port = match protocol {
                DesktopProtocol::Vnc => service_display_pill(report),
                DesktopProtocol::Rdp => service_listener_pill(report),
            };
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 36.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    card_frame(p, 3, 9.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                        if let Some(logo) = report.os_id.as_deref()
                            .and_then(|id| super::os_logo::texture(ui.ctx(), id))
                        {
                            ui.image((logo.id(), egui::Vec2::splat(22.0)));
                        } else {
                            ui.label(egui::RichText::new(crate::lucide::MONITOR).size(18.0).color(p.text_secondary));
                        }
                    });
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(egui::RichText::new(headline).size(18.0).strong()).wrap());
                        let detail = match (subtitle.is_empty(), port) {
                            (true, Some(port)) => port,
                            (false, Some(port)) => format!("{subtitle} · {port}"),
                            (_, None) => subtitle,
                        };
                        if !detail.is_empty() {
                            ui.add(egui::Label::new(egui::RichText::new(detail).small().color(p.text_muted)).wrap());
                        }
                    });
                },
            );
        },
    );
}

fn service_display_pill(report: &super::setup::model::ServiceInventoryReport) -> Option<String> {
    report
        .vnc
        .displays
        .first()
        .map(|d| format!("Display {} → :{}", d.display, d.port))
}

fn service_listener_pill(report: &super::setup::model::ServiceInventoryReport) -> Option<String> {
    report
        .rdp
        .listeners
        .first()
        .map(|l| format!("Port {}", l.port))
}

fn show_check_strip(
    ui: &mut egui::Ui,
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
    handshake: Option<&Result<String, String>>,
    p: &crate::theme::ThemePalette,
) {
    let service = report.service(protocol);
    let installed_val = match (service.installed, service.version.as_deref()) {
        (Some(true), Some(v)) => v.to_owned(),
        (Some(true), None) => "Detected".into(),
        (Some(false), _) => "Not installed".into(),
        (None, _) => "Unknown".into(),
    };
    let svc_active = service.unit_active == Some(true) || service.manual_process == Some(true);
    let svc_val = if service.connection_enabled == Some(false) {
        "Remote access disabled"
    } else if service.manual_process == Some(true) {
        "Manual process"
    } else if service.unit_active == Some(true) {
        "Active"
    } else if service.unit_active == Some(false) {
        "Inactive"
    } else {
        "Unavailable"
    };
    let hs_val = match handshake {
        Some(Ok(_)) => {
            if protocol == DesktopProtocol::Vnc {
                "VNC 3.8"
            } else {
                "RDP OK"
            }
        }
        Some(Err(_)) => "Failed",
        None => "Not tested",
    };
    let ssh_user = report.user.as_deref().unwrap_or("unknown");

    let service_status = if service.unit_failed == Some(true) {
        Some(false)
    } else if svc_active && service.connection_enabled != Some(false) {
        Some(true)
    } else {
        None
    };
    let (package_label, service_label) = match (protocol, report.os_id.as_deref()) {
        (DesktopProtocol::Rdp, Some("windows")) => ("RDP package", "RDP service"),
        (DesktopProtocol::Rdp, _) => ("xrdp package", "xrdp service"),
        (DesktopProtocol::Vnc, _) => ("VNC package", "VNC service"),
    };
    let items: &[(&str, Option<bool>, &str)] = &[
        ("SSH", Some(true), ssh_user),
        (package_label, service.installed.filter(|installed| *installed), &installed_val),
        (service_label, service_status, if service.unit_failed == Some(true) { "Failed" } else { svc_val }),
        ("Handshake", handshake.map(Result::is_ok), hs_val),
    ];

    let gap = 10.0;
    let columns = if ui.available_width() >= 480.0 { 4 } else { 2 };
    let column_width = (ui.available_width() - gap * (columns - 1) as f32) / columns as f32;
    for (index, chunk) in items.chunks(columns).enumerate() {
        if index > 0 { ui.add_space(3.0); }
        let row = ui.horizontal_top(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.x = gap;
            for &(title, ok, val) in chunk {
                ui.allocate_ui_with_layout(
                    egui::vec2(column_width, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(column_width);
                        check_item(ui, title, ok, val, p);
                    },
                );
            }
        }).response.rect;
        for column in 1..chunk.len() {
            let x = row.left() + (column_width + gap) * column as f32 - gap / 2.0;
            ui.painter().vline(x, (row.top() + 2.0)..=(row.bottom() - 2.0), status_divider(p));
        }
    }

}

fn check_item(ui: &mut egui::Ui, title: &str, ok: Option<bool>, val: &str, p: &crate::theme::ThemePalette) {
    let (glyph, color) = match ok {
        Some(true) => ("✓", p.success),
        Some(false) => ("✗", p.danger),
        None => ("–", p.text_muted),
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.label(egui::RichText::new(glyph).strong().color(color));
        ui.vertical(|ui| {
            ui.set_min_width(0.0);
            ui.add(egui::Label::new(egui::RichText::new(title).small().color(p.text_muted)).wrap());
            let val_resp = ui.add(
                egui::Label::new(
                    egui::RichText::new(val)
                        .small()
                        .strong()
                        .color(p.text_primary),
                )
                .wrap(),
            );
            if val.len() > 22 {
                val_resp.on_hover_text(val);
            }
        });
    });
}

fn show_exposure_warning(
    ui: &mut egui::Ui,
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
    busy: bool,
    p: &crate::theme::ThemePalette,
) -> ExposureAction {
    let port = match protocol {
        DesktopProtocol::Rdp => report
            .rdp
            .listeners
            .iter()
            .find(|l| l.port != 0)
            .map_or(3389, |l| l.port),
        DesktopProtocol::Vnc => report
            .vnc
            .displays
            .iter()
            .map(|d| d.port)
            .chain(report.vnc.listeners.iter().map(|l| l.port))
            .max()
            .unwrap_or(DEFAULT_VNC_PORT),
    };

    let fix = (protocol == DesktopProtocol::Rdp)
        .then(|| super::setup::plan::build_plan(report, protocol, Intent::RestrictXrdp));
    let mut action = ExposureAction::None;
    let frame = egui::Frame::none()
        .fill(tonal_fill(p.bg_card, p.warning, 18.0))
        .rounding(Rounding::same(10.0))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::symmetric(10.0, 6.0));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let body = format!(
            "Port {port} accepts connections from other machines. Restrict the listener to localhost to use SSH tunnel access."
        );
        let button = |width: f32| {
            egui::Button::new(
                egui::RichText::new("Fix")
                    .size(11.0)
                    .strong()
                    .color(p.warning),
            )
            .fill(tonal_fill(p.bg_card, p.warning, 22.0))
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(8.0))
            .min_size(egui::vec2(width, 28.0))
        };

        if ui.available_width() >= 460.0 {
            let button_width = 96.0;
            let text_width = (ui.available_width() - button_width - 46.0).max(160.0);
            ui.horizontal(|ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(egui::RichText::new("⚠").size(16.0).color(p.warning));
                ui.allocate_ui_with_layout(
                    egui::vec2(text_width, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(text_width);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new("Open to your whole network")
                                    .size(12.0)
                                    .strong()
                                    .color(p.warning),
                            )
                            .wrap(),
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(body).small().color(p.text_secondary),
                            )
                            .wrap(),
                        );
                    },
                );
                if let Some(fix) = &fix {
                    let response = ui.add_enabled(!busy && fix.is_ok(), button(button_width));
                    let response = if let Err(reason) = fix {
                        response.on_disabled_hover_text(*reason)
                    } else {
                        response
                    };
                    if response.clicked() {
                        action = ExposureAction::Fix;
                    }
                }
            });
        } else {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    ui.label(egui::RichText::new("⚠").size(16.0).color(p.warning));
                    ui.add_space(8.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new("Open to your whole network")
                                .size(12.0)
                                .strong()
                                .color(p.warning),
                        )
                        .wrap(),
                    );
                });
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(egui::RichText::new(body).small().color(p.text_secondary))
                        .wrap(),
                );
                ui.add_space(8.0);
                let full_width = ui.available_width();
                if let Some(fix) = &fix {
                    let response = ui.add_enabled(!busy && fix.is_ok(), button(full_width));
                    let response = if let Err(reason) = fix {
                        response.on_disabled_hover_text(*reason)
                    } else {
                        response
                    };
                    if response.clicked() {
                        action = ExposureAction::Fix;
                    }
                }
            });
        }
    });
    action
}
