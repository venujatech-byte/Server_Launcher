#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExposureAction {
    None,
    Fix,
    Setup,
    ManualSteps,
}

fn show_service_inventory(
    ui: &mut egui::Ui,
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
    configured_port: u16,
    busy: bool,
    auth_result: Option<&Result<String, String>>,
    p: &crate::theme::ThemePalette,
) -> ExposureAction {
    let _ = configured_port;
    let service = report.service(protocol);
    let handshake = report.handshake(protocol);

    card_frame(p, 2, 12.0).inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        show_status_hero(ui, report, protocol, p);
        ui.add_space(5.0);
        egui::Frame::none()
            .fill(tier_fill(p, 3))
            .rounding(Rounding::same(10.0))
            .stroke(Stroke::NONE)
            .inner_margin(egui::Margin::same(8.0))
            .show(ui, |ui| {
                show_check_strip(ui, report, protocol, handshake.or(auth_result), p);
            });
    });

    let mut action = ExposureAction::None;
    if service.exposure() == super::setup::model::Exposure::AllInterfaces {
        action = show_exposure_warning(ui, report, protocol, busy, p);
    }
    if report.os_id.as_deref() != Some("windows") {
        let mut packages = super::setup::registry::status_packages(report, protocol);
        if protocol == DesktopProtocol::Vnc {
            packages.retain(|package| *package != "pulseaudio-utils");
            packages.push("xclip");
        }
        if !packages.is_empty() {
            status_card(ui, p, crate::lucide::LAYERS, "Setup prerequisites", |ui| {
                ui.add_space(3.0);
                let mut prerequisite = |label: &str, status: &str, present: Option<bool>, divider: bool| {
                    if divider {
                        let row = ui.available_rect_before_wrap();
                        let y = row.top() - ui.spacing().item_spacing.y / 2.0;
                        ui.painter().hline(
                            row.x_range(),
                            y,
                            Stroke::new(1.0_f32, p.text_muted.gamma_multiply(0.15)),
                        );
                    }
                    ui.horizontal_top(|ui| {
                        let (mark, color) = match present {
                            Some(true) => (crate::lucide::CHECK, p.success),
                            Some(false) => (crate::lucide::CIRCLE_DOT, p.warning),
                            None => (crate::lucide::INFO, p.text_muted),
                        };
                        ui.label(egui::RichText::new(mark).color(color));
                        let label_width = (ui.available_width() * 0.48).min(200.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(label_width, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(label_width);
                                ui.add(egui::Label::new(label).wrap());
                            },
                        );
                        ui.add(egui::Label::new(status).wrap());
                    });
                };
                let xfce = report.has_xfce_session().then_some(true);
                prerequisite("XFCE desktop", if xfce.is_some() { "Detected" } else { "Session entry not detected" }, xfce, false);
                for package in packages {
                    let installed = report.installed_packages.iter().find(|entry| entry.name == package);
                    let (status, present) = match installed {
                        Some(entry) => (format!("Installed · {}", entry.version), Some(true)),
                        None if report.package_scan_complete == Some(true) => ("Not installed".into(), Some(false)),
                        None => ("Unknown".into(), None),
                    };
                    let label = if package == "xclip" { "xclip · VNC clipboard image sharing" } else { package };
                    prerequisite(label, &status, present, true);
                }
            });
        }
    }

    let mut setup_method = |ui: &mut egui::Ui| {
        status_card(ui, p, crate::lucide::SETTINGS, "Setup method", |ui| {
            ui.horizontal_wrapped(|ui| {
                let automatic = format!("{}  Automatic setup", crate::lucide::ZAP);
                if ui.add(compact_tonal_button(&automatic, p.accent, p.accent_text)).clicked() {
                    action = ExposureAction::Setup;
                }
                let manual = format!("{}  Manual steps", crate::lucide::CLIPBOARD);
                if ui.add(compact_tonal_button(&manual, p.bg_button, p.text_primary)).clicked() {
                    action = ExposureAction::ManualSteps;
                }
            });
            ui.add(
                egui::Label::new(
                    egui::RichText::new("Review the available setup actions and their commands.")
                        .color(p.text_muted),
                )
                .wrap()
                .halign(egui::Align::Min),
            );
        });
    };
    let next_steps = |ui: &mut egui::Ui| {
        status_card(ui, p, crate::lucide::MONITOR, "Next steps", |ui| {
            let mut number = 0;
            let mut step = |text: &str| {
                number += 1;
                ui.horizontal_top(|ui| {
                    egui::Frame::none()
                        .fill(tier_fill(p, 3))
                        .rounding(Rounding::same(999.0))
                        .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                        .show(ui, |ui| { ui.small(number.to_string()); });
                    ui.add(egui::Label::new(text).wrap());
                });
            };
            if service.installed != Some(true) {
                step("Review and install missing packages in Setup.");
            }
            if protocol == DesktopProtocol::Vnc && report.os_id.as_deref() != Some("windows") {
                if report.vnc_session_file != Some(true) {
                    step("Configure the VNC desktop session in Setup.");
                }
                if report.vnc_password_file_status == Some(super::setup::model::VncPasswordFileStatus::Missing) {
                    step("Set a VNC password in Setup.");
                }
            }
            if !matches!(service.state(), super::setup::model::ServiceState::RunningSystemd | super::setup::model::ServiceState::RunningManual) {
                step("Start the service when setup is complete.");
            }
            step("Use Test connection to check the desktop handshake.");
        });
    };
    if handshake.is_some_and(Result::is_ok) {
        setup_method(ui);
    } else if ui.available_width() >= 440.0 {
        ui.columns(2, |columns| {
            setup_method(&mut columns[0]);
            next_steps(&mut columns[1]);
        });
    } else {
        setup_method(ui);
        next_steps(ui);
    }
    action
}

fn status_card(
    ui: &mut egui::Ui,
    palette: &crate::theme::ThemePalette,
    icon: &str,
    title: &str,
    content: impl FnOnce(&mut egui::Ui),
) {
    ui.add_space(6.0);
    card_frame(palette, 2, 12.0)
        .inner_margin(egui::Margin::same(12.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(icon).size(15.0).color(palette.text_secondary));
                ui.label(egui::RichText::new(title).size(13.0).strong());
            });
            ui.add_space(4.0);
            content(ui);
        });
}

fn status_divider(palette: &crate::theme::ThemePalette) -> Stroke {
    Stroke::new(1.0_f32, tonal_fill(tier_fill(palette, 2), palette.text_muted, 38.0))
}

fn status_line(
    readiness: super::setup::model::Readiness,
    palette: &crate::theme::ThemePalette,
) -> (&'static str, Color32) {
    use super::setup::model::Readiness::*;
    match readiness {
        Ready => ("Running and ready", palette.success),
        InstalledStopped => ("Installed, not running", palette.warning),
        Failed => ("Service failed", palette.danger),
        RunningSystemd => ("Running · handshake not tested", palette.warning),
        RunningManual => ("Running process · handshake not tested", palette.warning),
        RunningNotReachable => ("Running, not reachable", palette.warning),
        NotReachable => ("Connection check failed", palette.warning),
        HandshakeSucceededUnconfirmed => ("Handshake succeeded", palette.warning),
        NotInstalled => ("Not installed", palette.text_muted),
        LimitedDetection => ("Limited detection", palette.text_muted),
        Unknown => ("Status unknown", palette.text_muted),
    }
}

#[test]
fn readiness_status_colors_follow_every_theme() {
    use super::setup::model::Readiness;
    for theme in crate::theme::ThemeMode::all() {
        let palette = theme.palette();
        assert_eq!(status_line(Readiness::Ready, &palette).1, palette.success);
        assert_eq!(status_line(Readiness::Failed, &palette).1, palette.danger);
        assert_eq!(status_line(Readiness::Unknown, &palette).1, palette.text_muted);
    }
}

fn reviewed_stop_scope(
    mut plan: super::setup::plan::ActionPlan,
    rdp_only: bool,
) -> super::setup::plan::ActionPlan {
    if rdp_only {
        plan.steps.retain(|step| step.id == "stop");
    }
    plan
}

fn is_destructive_intent(intent: Intent) -> bool {
    matches!(
        intent,
        Intent::Stop | Intent::RestrictXrdp | Intent::Uninstall | Intent::UninstallReset | Intent::RemoveUnusedAptDependencies | Intent::RemoveAudio | Intent::RemoveDesktop | Intent::RemoveDesktopData | Intent::DisableWindowsRdp
    )
}

fn service_stop_verification_failure(
    service: &super::setup::model::ServiceInventory,
) -> Option<&'static str> {
    match service.unit_active {
        Some(false) => None,
        Some(true) => Some("the service is still active"),
        None => Some("the service state is unknown"),
    }
}

fn windows_rdp_disable_verification_failure(
    report: &super::setup::model::ServiceInventoryReport,
) -> Option<&'static str> {
    if report.os_id.as_deref() != Some("windows")
        || report.rdp.connection_enabled != Some(false)
        || report.rdp.unit_active != Some(false)
        || report.rdp.unit_enabled != Some(false)
    {
        return Some("The scan did not confirm disabled RDP connections, a stopped service, and disabled TermService startup.");
    }
    None
}

fn removal_verification_failure(
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
) -> Option<String> {
    use super::setup::model::InitSystem;

    let service = report.service(protocol);
    let mut reasons = Vec::new();
    match service.installed {
        Some(false) => {}
        Some(true) => reasons.push("the package is still reported installed".to_owned()),
        None => reasons.push("package installation state is unknown".to_owned()),
    }
    if !service.listener_scan_complete {
        reasons.push("the listener scan did not complete".into());
    }
    for listener in &service.listeners {
        reasons.push(format!(
            "{} still listens on {}:{} (PID: {}, owner: {})",
            listener.process.as_deref().unwrap_or("Unknown process"),
            listener.address,
            listener.port,
            listener.pid.map_or_else(|| "unknown".into(), |pid| pid.to_string()),
            listener.owner.as_deref().unwrap_or("unknown")
        ));
    }
    for display in &service.displays {
        reasons.push(format!(
            "display {} remains on port {} (owner: {})",
            display.display,
            display.port,
            display.user.as_deref().unwrap_or("unknown")
        ));
    }
    if service.manual_process == Some(true) {
        reasons.push("a matching manually started server process remains".into());
    }
    if service.unit_active == Some(true) {
        reasons.push("the service is still active".into());
    }
    if protocol == DesktopProtocol::Rdp && report.init_system == Some(InitSystem::Systemd) {
        if service.unit_active.is_none() {
            reasons.push("the xrdp service state is unknown".into());
        }
        match service.unit_enabled {
            Some(false) => {}
            Some(true) => reasons.push("the xrdp service is still enabled".into()),
            None => reasons.push("the xrdp enablement state is unknown".into()),
        }
        match report.xrdp_sesman_unit_active {
            Some(false) => {}
            Some(true) => reasons.push("the xrdp session manager is still active".into()),
            None => reasons.push("the xrdp session-manager state is unknown".into()),
        }
        match report.xrdp_sesman_unit_enabled {
            Some(false) => {}
            Some(true) => reasons.push("the xrdp session manager is still enabled".into()),
            None => reasons.push("the xrdp session-manager enablement state is unknown".into()),
        }
    }
    if protocol == DesktopProtocol::Vnc {
        if service.manual_process.is_none() {
            reasons.push("the VNC process scan is unknown".into());
        }
        match (service.unit_present, service.unit_active, service.unit_enabled) {
            (Some(false), _, Some(true)) => {
                reasons.push("a VNC service is reported enabled although no unit is present".into())
            }
            (Some(false), _, _) => {}
            (Some(true), Some(false), Some(false)) => {}
            (Some(true), Some(false), Some(true)) => {
                reasons.push("a VNC service is still enabled".into())
            }
            (Some(true), Some(true), _) => {}
            (Some(true), _, _) => reasons.push("the VNC service state is unknown".into()),
            (None, _, _) => reasons.push("the VNC service inventory is unknown".into()),
        }
    }
    (!reasons.is_empty()).then(|| reasons.join("; "))
}

fn session_removal_verification_failure(
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
) -> Option<&'static str> {
    let (owned, present) = match protocol {
        DesktopProtocol::Rdp => (report.rdp_session_owned.is_some(), report.rdp_session_file),
        DesktopProtocol::Vnc => (report.vnc_session_owned.is_some(), report.vnc_session_file),
    };
    if owned {
        Some("the Server Launcher ownership marker remains")
    } else {
        match present {
            Some(false) => None,
            Some(true) => Some("a session file remains"),
            None => Some("session-file state is unknown"),
        }
    }
}
