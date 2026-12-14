include!("../../../shared/remote_desktop/probe.rs");

fn needs_manual_install(
    report: Option<&super::setup::model::ServiceInventoryReport>,
    protocol: DesktopProtocol,
) -> bool {
    report.is_some_and(|report| {
        report.service(protocol).state() == super::setup::model::ServiceState::NotInstalled
            && super::setup::plan::build_plan(report, protocol, Intent::InstallAndStart).is_err()
    })
}

fn manual_install_button(
    ui: &mut egui::Ui,
    palette: &crate::theme::ThemePalette,
    enabled: bool,
    reason: &str,
    requested_manual_install: &mut bool,
) {
    let response = ui.add_enabled(
        enabled,
        compact_tonal_button(
            "Install manually",
            tonal_fill(palette.bg_card, palette.accent, 16.0),
            palette.accent,
        ),
    );
    let response = response.on_hover_text(reason);
    if response.clicked() {
        *requested_manual_install = true;
    }
}

fn show_service_footer(
    ui: &mut egui::Ui,
    report: Option<&super::setup::model::ServiceInventoryReport>,
    protocol: DesktopProtocol,
    palette: &crate::theme::ThemePalette,
    busy: bool,
    checking: bool,
    pending_intent: Option<Intent>,
    requested_intent: &mut Option<Intent>,
    requested_manual_install: &mut bool,
    open_desktop: &mut bool,
    test_enabled: bool,
    test_connection: &mut bool,
) {
    let actions = footer_actions(report, protocol, checking);
    let mut maintenance = Vec::new();

    if report.is_some_and(|report| {
        super::setup::plan::build_plan(report, protocol, Intent::InstallAudio).is_ok()
    }) {
        maintenance.insert(0, ("Install audio", Intent::InstallAudio, palette.accent, 16.0));
    }

    if report.is_some_and(|report| {
        super::setup::plan::build_plan(report, protocol, Intent::InstallVncClipboard).is_ok()
    }) {
        maintenance.push(("Install clipboard support", Intent::InstallVncClipboard, palette.accent, 16.0));
    }

    ui.horizontal_wrapped(|ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        for (label, intent, allowed) in actions {
            let plan_error = report
                .and_then(|report| super::setup::plan::build_plan(report, protocol, intent).err());
            if intent == Intent::InstallAndStart && plan_error.is_some() {
                continue;
            }
            if protocol == DesktopProtocol::Vnc && plan_error.is_some() && allowed && !checking {
                continue;
            }
            let enabled = allowed && !busy && plan_error.is_none();
            let reason = if busy {
                "Wait for the current action to finish."
            } else if !allowed {
                ""
            } else {
                plan_error.unwrap_or("Unavailable for this service state.")
            };
            let (fill, color) = match intent {
                Intent::Start | Intent::Restart => (palette.accent, palette.accent_text),
                Intent::Stop => (tonal_fill(Color32::BLACK, palette.danger, 78.0), Color32::WHITE),
                _ => (palette.accent_subtle, palette.accent),
            };
            footer_button(
                ui,
                label,
                intent,
                fill,
                color,
                enabled,
                reason,
                pending_intent == Some(intent),
                requested_intent,
            );
        }
        (*open_desktop, *test_connection) =
            desktop_connection_buttons(ui, protocol, !busy && !checking, test_enabled, palette);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if needs_manual_install(report, protocol) {
                manual_install_button(
                    ui,
                    palette,
                    !busy && !checking,
                    "No reviewed automatic install plan is available for this OS. Open the OS-specific manual install steps.",
                    requested_manual_install,
                );
            }
            for (label, intent, color, percent) in maintenance.into_iter().rev() {
                let plan_error = report.and_then(|report| {
                    super::setup::plan::build_plan(report, protocol, intent).err()
                });
                if protocol == DesktopProtocol::Vnc && plan_error.is_some() {
                    continue;
                }
                let enabled = !busy && plan_error.is_none();
                let reason = if busy {
                    "Wait for the current action to finish."
                } else {
                    plan_error.unwrap_or("Unavailable for this service state.")
                };
                footer_button(
                    ui,
                    label,
                    intent,
                    tonal_fill(palette.bg_card, color, percent),
                    color,
                    enabled,
                    reason,
                    pending_intent == Some(intent),
                    requested_intent,
                );
            }
        });
    });
}

fn show_vnc_footer(
    ui: &mut egui::Ui,
    report: Option<&super::setup::model::ServiceInventoryReport>,
    palette: &crate::theme::ThemePalette,
    busy: bool,
    checking: bool,
    requested_vnc_action: &mut Option<VncFooterAction>,
    requested_intent: &mut Option<Intent>,
    requested_manual_install: &mut bool,
    open_desktop: &mut bool,
    test_enabled: bool,
    test_connection: &mut bool,
) {
    use super::setup::model::ServiceState;
    let running = report.is_some_and(|report| {
        matches!(
            report.vnc.state(),
            ServiceState::RunningManual | ServiceState::RunningSystemd
        )
    });
    let can_manage = report.is_some() && !busy && !checking;
    let installed = report.is_some_and(|report| report.vnc.installed == Some(true));
    let not_installed = report.is_some_and(|report| {
        report.vnc.state() == super::setup::model::ServiceState::NotInstalled
    });
    let enabled = can_manage && installed;
    let disabled_reason = if busy {
        "Wait for the current action to finish."
    } else if checking {
        ""
    } else if not_installed {
        "Install TigerVNC before starting a VNC session."
    } else {
        "Scan the service first."
    };

    ui.horizontal_wrapped(|ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        if running {
            let restart = ui.add_enabled(
                enabled,
                compact_tonal_button(
                    &format!("{}  Restart VNC", crate::lucide::REFRESH_CW),
                    tonal_fill(palette.bg_card, palette.accent, 16.0),
                    palette.accent,
                ),
            );
            if restart.clicked() {
                *requested_vnc_action = Some(VncFooterAction::RestartSession);
            }
            let stop = ui.add_enabled(
                enabled,
                compact_tonal_button(
                    "■  Stop VNC",
                    tonal_fill(Color32::BLACK, palette.danger, 78.0),
                    Color32::WHITE,
                ),
            );
            if stop.clicked() {
                *requested_vnc_action = Some(VncFooterAction::StopSession);
            }
        } else {
            let start = ui.add_enabled(
                enabled,
                compact_tonal_button(
                    "▶  Start VNC",
                    tonal_fill(palette.bg_card, palette.success, 16.0),
                    palette.success,
                ),
            );
            if start.clicked() {
                *requested_vnc_action = Some(VncFooterAction::StartSession);
            }
        }
        let test = ui.add_enabled(
            enabled,
            compact_tonal_button(&format!("{}  Test login", crate::lucide::KEY), tier_fill(palette, 4), palette.text_primary),
        );
        if test.clicked() {
            *requested_vnc_action = Some(VncFooterAction::TestLogin);
        }
        if !enabled && !disabled_reason.is_empty() {
            ui.label(
                egui::RichText::new(disabled_reason)
                    .small()
                    .color(palette.text_muted),
            );
        }
        (*open_desktop, *test_connection) =
            desktop_connection_buttons(ui, DesktopProtocol::Vnc, !busy && !checking, test_enabled, palette);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut maintenance = Vec::new();
            if not_installed {
                if needs_manual_install(report, DesktopProtocol::Vnc) {
                    if can_manage {
                    manual_install_button(
                        ui,
                        palette,
                        true,
                        "No reviewed automatic install plan is available for this OS. Open the OS-specific manual install steps.",
                        requested_manual_install,
                    );
                    }
                } else {
                    maintenance.push(("Install", Intent::InstallAndStart, palette.accent, 16.0));
                }
            }
            for (label, intent, color, percent) in maintenance.into_iter().rev() {
                let plan_error = report.and_then(|report| {
                    super::setup::plan::build_plan(report, DesktopProtocol::Vnc, intent).err()
                });
                footer_button(
                    ui,
                    label,
                    intent,
                    tonal_fill(palette.bg_card, color, percent),
                    color,
                    (if intent == Intent::InstallAndStart {
                        can_manage
                    } else {
                        enabled
                    }) && plan_error.is_none(),
                    if enabled { plan_error.unwrap_or(disabled_reason) } else { disabled_reason },
                    false,
                    requested_intent,
                );
            }
        });
    });
}
