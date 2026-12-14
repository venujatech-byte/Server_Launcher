use super::{
    credentials::DesktopProtocol, profile::{RdpSecurity, DEFAULT_VNC_PORT}, setup::plan::Intent, ui_kit as kit,
};
use egui::{Align2, Color32, Order, Rounding, Stroke};
use std::{
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::{Duration, Instant},
};

type DetectionResult = Result<super::setup::model::ServiceInventoryReport, String>;
type ActionResult = Result<usize, String>;

include!("../../../shared/remote_desktop/probe/dialog_style.rs");

include!("../../../shared/remote_desktop/probe/setup_actions.rs");

include!("../../../shared/remote_desktop/probe/setup_inventory.rs");

include!("../../../shared/remote_desktop/probe/host_details.rs");

fn needs_manual_install(
    report: Option<&super::setup::model::ServiceInventoryReport>,
    protocol: DesktopProtocol,
) -> bool {
    report.is_some_and(|report| {
        report.service(protocol).state() == super::setup::model::ServiceState::NotInstalled
            && super::setup::plan::build_plan(report, protocol, Intent::InstallAndStart).is_err()
    })
}

fn footer_button(
    ui: &mut egui::Ui,
    label: &'static str,
    intent: Intent,
    fill: Color32,
    text_color: Color32,
    enabled: bool,
    disabled_reason: &str,
    pending: bool,
    requested_intent: &mut Option<Intent>,
) {
    let glyph = match intent {
        Intent::Start => "▶",
        Intent::Restart => crate::lucide::REFRESH_CW,
        Intent::Stop => "■",
        _ => crate::lucide::DOWNLOAD,
    };
    let caption = format!("{glyph}  {label}");
    let response = ui.add_enabled(enabled, compact_tonal_button(&caption, fill, text_color));
    let response = if !enabled && !disabled_reason.is_empty() {
        response.on_disabled_hover_text(disabled_reason)
    } else {
        response
    };
    if response.clicked() {
        *requested_intent = Some(intent);
    }
    if pending {
        ui.add(egui::Spinner::new().size(12.0));
    }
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

fn desktop_connection_buttons(
    ui: &mut egui::Ui,
    protocol: DesktopProtocol,
    enabled: bool,
    test_enabled: bool,
    palette: &crate::theme::ThemePalette,
) -> (bool, bool) {
    let label = match protocol {
        DesktopProtocol::Rdp => "Open RDP",
        DesktopProtocol::Vnc => "Open VNC",
    };
    let label = format!("{}  {label}", crate::lucide::EXTERNAL_LINK);
    let open = ui
        .add_enabled(enabled, compact_tonal_button(&label, palette.accent, palette.accent_text))
        .clicked();
    let test = ui
        .add_enabled(
            enabled && test_enabled,
            compact_tonal_button("Test connection", palette.bg_button, palette.text_primary),
        )
        .on_hover_text("Check the protocol handshake using this profile")
        .on_disabled_hover_text("Enable the desktop profile and wait for the current scan or action to finish.")
        .clicked();
    (open, test)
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

include!("../../../shared/remote_desktop/probe/session_state.rs");

impl ServerDetection {

    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        host: &crate::config::SshRemoteHost,
        protocol: DesktopProtocol,
        timeout: Duration,
        config_path: &std::path::Path,
        palette: &crate::theme::ThemePalette,
    ) -> bool {
        let mut open_desktop = false;
        let key = detection_key(host);
        if !self
            .history_cache
            .as_ref()
            .is_some_and(|(cached_key, _)| cached_key == &key)
        {
            self.history_cache = Some((key.clone(), super::setup::history::recent_for_host(host)));
        }
        let events = self
            .action_pending
            .as_ref()
            .map(|receiver| receiver.try_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for event in events {
            match event {
                super::setup::exec::ActionEvent::StepStarted {
                    index,
                    total,
                    title,
                } => {
                    self.action_status = title.to_owned();
                    self.action_progress = Some((index.saturating_sub(1), total));
                    let time = chrono::Local::now().format("%H:%M:%S");
                    append_setup_output(&mut self.action_logs, &format!("[{time}] Step {index}/{total}: {title}"));
                }
                super::setup::exec::ActionEvent::StepFinished {
                    index,
                    total,
                    title,
                    output,
                } => {
                    self.action_progress = Some((index, total));
                    self.action_status = if index == total {
                        String::new()
                    } else {
                        format!("Completed: {title}")
                    };
                    if !output.trim().is_empty() {
                        append_setup_output(&mut self.action_logs, &output);
                    }
                }
                super::setup::exec::ActionEvent::Output(output) => {
                    append_setup_output(&mut self.action_logs, &output);
                }
                super::setup::exec::ActionEvent::UnusedAptPackages(packages) => {
                    self.unused_apt_packages = packages.into_iter().map(|package| (package, false)).collect();
                }
                super::setup::exec::ActionEvent::HistoryWarning(warning) => {
                    self.action_history_warning = Some(warning);
                }
                super::setup::exec::ActionEvent::Finished {
                    result,
                    completed_step_titles,
                    total_steps,
                    verified_loopback_port,
                } => {
                    self.action_pending = None;
                    self.action_cancel = None;
                    self.history_cache = None;
                    let rejected = matches!(&result, Err(error) if error.starts_with("Sudo password was rejected."));
                    let retry = if rejected {
                        self.action_review.as_mut().is_some_and(|action| {
                            action.password_attempts += 1;
                            action.password_attempts < 3
                        })
                    } else {
                        false
                    };
                    if retry {
                        if let Some(action) = &self.action_review {
                            self.action_status = format!(
                                "Sudo password was rejected ({}/3). Enter it again.",
                                action.password_attempts
                            );
                        }
                    } else if let Some(action) = self.action_review.as_ref() {
                        let result = if rejected {
                            Err("Three sudo password attempts failed. Use the manual instructions or verify the account's sudo access.".into())
                        } else {
                            with_partial_progress(result, &completed_step_titles, total_steps)
                        };
                        if result.is_ok()
                            && matches!(
                                action.intent,
                                super::setup::plan::Intent::Start
                                    | super::setup::plan::Intent::Restart
                                    | super::setup::plan::Intent::RestrictXrdp
                                    | super::setup::plan::Intent::InstallAndStart
                            )
                        {
                            if action.intent != super::setup::plan::Intent::InstallAndStart
                                || verified_loopback_port.is_some()
                            {
                                self.action_port_update = Some((
                                    action.host.id.clone(),
                                    action.key.clone(),
                                    action.protocol,
                                    Instant::now(),
                                    verified_loopback_port,
                                ));
                            }
                        }
                        if result.is_ok() && action.protocol == DesktopProtocol::Rdp
                            && action.intent == Intent::Start
                            && action.os_id.as_deref() != Some("windows")
                        {
                            // A successful non-loopback start is restricted to Ubuntu's default port.
                            self.started_xrdp = Some((
                                action.key.clone(),
                                verified_loopback_port.unwrap_or(3389),
                                verified_loopback_port.is_some(),
                            ));
                        }
                        // For destructive actions (Uninstall) or successful installs, clear the
                        // stale cached result immediately so the UI shows the scan placeholder
                        // instead of the old state while the post-action rescan runs.
                        if matches!(
                            action.intent,
                            super::setup::plan::Intent::Uninstall
                                | super::setup::plan::Intent::InstallAndStart
                        ) {
                            self.last = None;
                        }
                        if result.is_ok()
                            && action.protocol == DesktopProtocol::Vnc
                            && action.intent == Intent::InstallAndStart
                        {
                            self.active_tab = ServiceTab::Setup;
                        }
                        match &result {
                            Ok(_) => append_setup_output(&mut self.action_logs, "Done"),
                            Err(error) => append_setup_output(&mut self.action_logs, error),
                        }
                        self.action_result = Some(result);
                        self.start(action.host.clone(), action.key.clone(), timeout, ui.ctx().clone());
                    }
                    self.action_password.clear();
                    self.action_vnc_password.clear();
                    self.action_vnc_password_confirm.clear();
                }
            }
        }
        if let Some((_, receiver)) = &self.pending {
            use std::sync::mpsc::TryRecvError;
            match receiver.try_recv() {
                Ok(result) => {
                    self.last = self
                        .pending
                        .take()
                        .map(|(key, _)| (key, result, Instant::now()));
                }
                Err(TryRecvError::Disconnected) => {
                    self.last = self.pending.take().map(|(key, _)| {
                        (
                            key,
                            Err("The server scan stopped unexpectedly.".into()),
                            Instant::now(),
                        )
                    });
                }
                Err(TryRecvError::Empty) => {}
            }
        }

        let can_scan = !host.host.trim().is_empty() && !host.user.trim().is_empty();
        let has_current_result = self
            .last
            .as_ref()
            .is_some_and(|(tested, _, _)| tested == &key);
        let current_report = self
            .last
            .as_ref()
            .filter(|(tested, result, _)| tested == &key && result.is_ok())
            .and_then(|(_, result, _)| result.as_ref().ok())
            .cloned();
        let partial_scan = current_report.as_ref().is_some_and(|report| report.scan_issue.is_some());
        let scan_failed = self.last.as_ref().is_some_and(|(tested, result, _)| tested == &key && result.is_err());
        let busy = self.action_review.is_some()
            || self.action_pending.is_some()
            || self
                .vnc_session_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.pending.is_some())
            || self
                .vnc_login_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.pending.is_some())
            || self.vnc_stop_pending.is_some();
        let pending_intent = self.action_review.as_ref().map(|action| action.intent);
        let checking = self.pending.is_some();
        let test_enabled = can_scan && match protocol {
            DesktopProtocol::Rdp => host.rdp.as_ref().is_some_and(|profile| profile.enabled),
            DesktopProtocol::Vnc => host.vnc.as_ref().is_some_and(|profile| profile.enabled),
        };
        let auth_result = if protocol == DesktopProtocol::Vnc {
            self.vnc_auth_result
                .as_ref()
                .filter(|(tested, _)| tested == &key)
                .map(|(_, result)| result.clone())
        } else {
            None
        };

        let mut requested_intent = None;
        let mut requested_setup_action = None;
        let mut requested_undo = None;
        let mut requested_vnc_action = None;
        let mut requested_manual_install = false;
        let mut request_manual_scan = false;
        let mut test_connection = false;
        let mut open = self.scan_window_open;
        if open {
            let window_title = match protocol {
                DesktopProtocol::Rdp => "Service Manager — xrdp",
                DesktopProtocol::Vnc => "Service Manager — TigerVNC",
            };
            let screen = ui.ctx().screen_rect();
            let window_w = 600.0_f32.min((screen.width() - 72.0).max(220.0));
            let window_h = 680.0_f32.min((screen.height() - 64.0).max(260.0));
            egui::Window::new(window_title)
                .id(egui::Id::new(("service_manager_window", protocol as u8)))
                .order(Order::Foreground)
                .title_bar(false)
                .resizable(false)
                .fixed_size(egui::vec2(window_w, window_h))
                .frame(
                    egui::Frame::window(&ui.ctx().style())
                        .inner_margin(egui::Margin::symmetric(20.0, 16.0))
                        .stroke(Stroke::NONE)
                        .shadow(egui::epaint::Shadow {
                            offset: egui::vec2(0.0, 6.0),
                            blur: 18.0,
                            spread: 2.0,
                            color: egui::Color32::from_black_alpha(140),
                        }),
                )
                .show(ui.ctx(), |ui| {
                    kit::apply_text_styles(ui);
                    *ui.visuals_mut() = palette.egui_visuals();
                    // — compact custom title bar —
                    ui.horizontal(|ui| {
                        ui.add_space(2.0);
                        egui::Frame::none()
                            .fill(palette.accent)
                            .rounding(Rounding::same(10.0))
                            .inner_margin(egui::Margin::same(9.0))
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(crate::lucide::MONITOR)
                                    .size(20.0).color(palette.accent_text));
                            });
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(match protocol {
                                DesktopProtocol::Rdp => "xrdp",
                                DesktopProtocol::Vnc => "TigerVNC",
                            }).size(16.0).strong().color(palette.text_primary));
                            ui.label(egui::RichText::new("Service Manager").size(10.5).color(palette.text_muted));
                        });
                        if self.pending.is_some() {
                            ui.add_space(2.0);
                            ui.spinner();
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            // Close button: x icon, ghost style
                            if icon_button(ui, crate::lucide::X, "Close", palette).clicked() {
                                open = false;
                            }
                            let scan_enabled = can_scan && self.pending.is_none();
                            let scan_resp = if scan_enabled && (scan_failed || partial_scan) {
                                let (label, color) = if scan_failed { ("Scan failed", palette.danger) } else { ("Scan incomplete", palette.warning) };
                                ui.add(compact_tonal_button(label, tonal_fill(palette.bg_card, color, 20.0), color))
                                    .on_hover_text("Retry the service scan")
                            } else {
                                icon_button(ui, crate::lucide::REFRESH_CW, "Scan again", palette)
                            };
                            if scan_enabled && scan_resp.clicked() {
                                self.start(host.clone(), key.clone(), timeout, ui.ctx().clone());
                            }
                        });
                    });
                    ui.add_space(4.0);
                    // Top tab bar: Status | Host details | Manual steps | Recent service changes.
                    egui::Frame::none()
                        .fill(tier_fill(palette, 1))
                        .rounding(Rounding::same(10.0))
                        .stroke(Stroke::NONE)
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            egui::ScrollArea::horizontal()
                                .id_salt(("service_manager_tabs", protocol as u8))
                                .scroll_bar_visibility(
                                    egui::containers::scroll_area::ScrollBarVisibility::AlwaysHidden,
                                )
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let tabs: &[(&str, ServiceTab)] = &[
                                            ("Status", ServiceTab::Status),
                                            ("Host details", ServiceTab::HostDetails),
                                            ("Setup", ServiceTab::Setup),
                                            ("Manual steps", ServiceTab::ManualSteps),
                                            ("Recent service changes", ServiceTab::RecentChanges),
                                        ];
                                        for &(label, tab) in tabs {
                                            let active = self.active_tab == tab;
                                            let btn = egui::Button::new(
                                                egui::RichText::new(label)
                                                    .size(11.0)
                                                    .strong()
                                                    .color(if active {
                                                        palette.accent_text
                                                    } else {
                                                        palette.text_muted
                                                    }),
                                            )
                                            .fill(if active {
                                                palette.accent
                                            } else {
                                                Color32::TRANSPARENT
                                            })
                                            .stroke(Stroke::NONE)
                                            .rounding(Rounding::same(8.0))
                                            .min_size(egui::vec2(72.0, 30.0));
                                            if ui.add(btn).clicked() {
                                                self.active_tab = tab;
                                            }
                                        }
                                    });
                                });
                        });
                    let footer_height = if window_w < 460.0 { 92.0 } else { 54.0 }
                        + if self.desktop_sign_in_error.is_some() { 26.0 } else { 0.0 };
                    let content_height = (ui.available_height() - footer_height).max(80.0);
                    ui.style_mut().spacing.scroll.floating = false;
                    ui.style_mut().spacing.scroll.bar_width = 6.0;
                    ui.style_mut().spacing.scroll.bar_inner_margin = 2.0;
                    ui.style_mut().spacing.scroll.bar_outer_margin = 2.0;
                    ui.style_mut().spacing.scroll.handle_min_length = 24.0;
                    egui::ScrollArea::vertical()
                        .id_salt((
                            "service_manager_scroll",
                            protocol as u8,
                            self.active_tab as u8,
                        ))
                        .max_height(content_height)
                        .min_scrolled_height(content_height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_min_width(0.0);
                    if self.pending.is_some() && !has_current_result {
                        show_service_scan_placeholder(ui, protocol);
                    }
                    if let Some((_, result, _)) = self.last.as_ref().filter(|(tested, _, _)| tested == &key) {
                        match result {
                            Ok(report) => {
                                let report = (*report).clone();
                                if let Some(issue) = &report.scan_issue {
                                    ui.colored_label(palette.warning, "Scan incomplete · showing recognized data");
                                    ui.weak("Scan again before changing the service.");
                                    show_scan_details(ui, issue, &report.raw_output, palette);
                                }
                                let history = self
                                    .history_cache
                                    .as_ref()
                                    .filter(|(history_key, _)| history_key == &key)
                                    .map(|(_, result)| result);
                                match self.active_tab {
                                    ServiceTab::Status => {
                                        let exposure_action = show_service_inventory(
                                            ui,
                                            &report,
                                            protocol,
                                            host.vnc.as_ref().map_or(0, |profile| profile.port),
                                            busy || checking || partial_scan,
                                            auth_result.as_ref(),
                                            palette,
                                        );
                                        match exposure_action {
                                            ExposureAction::Setup => self.active_tab = ServiceTab::Setup,
                                            ExposureAction::Fix => requested_setup_action = Some((protocol, Intent::RestrictXrdp)),
                                            ExposureAction::ManualSteps => {
                                                self.manual_protocol = Some(protocol);
                                                self.active_tab = ServiceTab::ManualSteps;
                                            }
                                            ExposureAction::None => {}
                                        }
                                    }
                                    ServiceTab::Setup => {
                                        if show_setup_inventory(
                                            ui,
                                            host,
                                            &report,
                                            palette,
                                            protocol,
                                            busy || checking,
                                            &mut request_manual_scan,
                                            &mut requested_setup_action,
                                            &mut self.manual_protocol,
                                        ) {
                                            self.active_tab = ServiceTab::ManualSteps;
                                        }
                                    }
                                    ServiceTab::HostDetails => {
                                        Self::show_accordion_panel(
                                            ui,
                                            &report,
                                            protocol,
                                            host.vnc.as_ref().map_or(0, |profile| profile.port),
                                                                                        &mut request_manual_scan,
                                            &mut self.manual_copied,
                                            palette,
                                            ServiceTab::
HostDetails,
                                        );
                                    }
                                    ServiceTab::ManualSteps => {
                                        let mut manual_protocol = self.manual_protocol.unwrap_or(protocol);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.selectable_value(&mut manual_protocol, DesktopProtocol::Rdp, "RDP");
                                            ui.selectable_value(&mut manual_protocol, DesktopProtocol::Vnc, "VNC");
                                        });
                                        self.manual_protocol = Some(manual_protocol);
                                        Self::show_accordion_panel(
                                            ui,
                                            &report,
                                            manual_protocol,
                                            host.vnc.as_ref().map_or(5901, |profile| profile.port),
                                            &mut request_manual_scan,
                                            &mut self.manual_copied,
                                            palette,
                                            ServiceTab::ManualSteps,
                                        );
                                        ui.add_space(8.0);
                                        ui.collapsing("OS reference", |ui| {
                                            let entries = super::setup::registry::references();
                                            if entries.is_empty() {
                                                ui.label("Installer reference unavailable.");
                                                return;
                                            }
                                            let current = self.manual_reference.unwrap_or(0).min(entries.len() - 1);
                                            let mut selected = current;
                                            egui::ComboBox::from_id_salt("setup_os_reference")
                                                .selected_text(&entries[current].label)
                                                .show_ui(ui, |ui| {
                                                    for (index, entry) in entries.iter().enumerate() {
                                                        ui.selectable_value(&mut selected, index, &entry.label);
                                                    }
                                                });
                                            self.manual_reference = Some(selected);
                                            let reference = &entries[selected];
                                            ui.weak(format!(
                                                "Priority {} · {} · RDP {} · VNC {}",
                                                reference.priority,
                                                reference.release,
                                                reference.rdp_difficulty,
                                                reference.vnc_difficulty,
                                            ));
                                            ui.weak(format!(
                                                "Init: {} · RDP service: {} · VNC service: {}",
                                                reference.init,
                                                reference.rdp_service,
                                                reference.vnc_service,
                                            ));
                                            ui.weak(format!(
                                                "Support: RDP {} · VNC {} · RDP audio: {} · VNC audio: Linux output over SSH",
                                                reference.rdp_support,
                                                reference.vnc_support,
                                                reference.rdp_audio,
                                            ));
                                            ui.label(&reference.note);
                                            for (title, protocol, port) in [
                                                ("RDP guide", DesktopProtocol::Rdp, 3389),
                                                ("VNC guide", DesktopProtocol::Vnc, 5901),
                                            ] {
                                                ui.collapsing(title, |ui| {
                                                    if let Some(instructions) = super::setup::manual::instructions(
                                                        &reference.report,
                                                        protocol,
                                                        port,
                                                    ) {
                                                        ui.label(instructions.note);
                                                        if !instructions.install.is_empty() {
                                                            show_manual_commands(ui, "Install", &instructions.install, &mut self.manual_copied, palette);
                                                        }
                                                        if !instructions.start.is_empty() {
                                                            show_manual_commands(ui, "Start", &instructions.start, &mut self.manual_copied, palette);
                                                        }
                                                        if !instructions.verify.is_empty() {
                                                            show_manual_commands(ui, "Verify", &instructions.verify, &mut self.manual_copied, palette);
                                                        }
                                                    } else {
                                                        ui.label("No automatic recipe is recorded; follow the distribution's official manual steps.");
                                                    }
                                                    let (note, commands) = super::setup::manual::uninstall_instructions(&reference.report, protocol);
                                                    ui.weak(note);
                                                    show_manual_commands(ui, "Uninstall", &commands, &mut self.manual_copied, palette);
                                                    if protocol == DesktopProtocol::Vnc {
                                                        ui.weak("VNC does not carry audio.");
                                                    }
                                                });
                                            }
                                        });
                                    }
                                    ServiceTab::RecentChanges => {
                                        requested_undo = show_service_history(
                                            ui,
                                            host,
                                            protocol,
                                            &report,
                                            history,
                                            !partial_scan && self.action_review.is_none() && self.action_pending.is_none(),
                                            palette,
                                        );
                                    }
                                }
                            }
                            Err(error) => {
                                ui.colored_label(
                                    ui.visuals().error_fg_color,
                                    scan_error_hint(error).unwrap_or("Remote service scan failed."),
                                );
                                let (detail, output) = error.split_once(super::setup::detect::SCAN_OUTPUT_SEPARATOR)
                                    .unwrap_or((error.as_str(), "SSH returned no output."));
                                show_scan_details(ui, detail, output, palette);
                            }
                        }
                    }
                        }); // end ScrollArea
                    ui.add_space(6.0);
                    card_frame(palette, 2, 12.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                        if protocol == DesktopProtocol::Vnc
                            && !current_report.as_ref().is_some_and(|report| report.os_id.as_deref() == Some("windows"))
                        {
                            show_vnc_footer(
                                ui,
                                current_report.as_ref(),
                                palette,
                                busy || partial_scan,
                                checking,
                                &mut requested_vnc_action,
                                &mut requested_intent,
                                &mut requested_manual_install,
                                &mut open_desktop,
                                test_enabled,
                                &mut test_connection,
                            );
                        } else {
                            show_service_footer(
                                ui,
                                current_report.as_ref(),
                                protocol,
                                palette,
                                busy || partial_scan,
                                checking,
                                pending_intent,
                                &mut requested_intent,
                                &mut requested_manual_install,
                                &mut open_desktop,
                                test_enabled,
                                &mut test_connection,
                            );
                        }
                        if self.action_review.is_none() {
                            if let Some(error) = &self.desktop_sign_in_error {
                                ui.colored_label(palette.warning, error);
                            }
                        }
                    });
                });
            self.scan_window_open = open;
        }
        if requested_manual_install {
            self.active_tab = ServiceTab::ManualSteps;
        }
        if test_connection {
            self.active_tab = ServiceTab::Status;
            self.start_scan(host.clone(), key.clone(), timeout, ui.ctx().clone(), Some(protocol));
        } else if request_manual_scan && self.pending.is_none() {
            self.start(host.clone(), key.clone(), timeout, ui.ctx().clone());
        }

        if let Some(action) = requested_vnc_action {
            let detected_display = current_report.as_ref().and_then(Self::report_vnc_display);
            match action {
                VncFooterAction::StartSession | VncFooterAction::RestartSession => {
                    let restart = action == VncFooterAction::RestartSession;
                    let display = if restart {
                        detected_display.unwrap_or_else(|| self.vnc_display.max(1))
                    } else {
                        self.vnc_display.max(1)
                    };
                    self.vnc_display = display;
                    self.vnc_session_dialog = Some(VncSessionDialog {
                        host: host.clone(),
                        key: key.clone(),
                        timeout,
                        restart,
                        display,
                        resolution_idx: VNC_RESOLUTIONS
                            .iter()
                            .position(|&(_, resolution)| resolution == "1280x720")
                            .unwrap_or_default(),
                        depth_idx: self.vnc_depth_idx,
                        custom_res: self.vnc_custom_res.clone(),
                        prefill_note: restart,
                        owner: current_report
                            .as_ref()
                            .map(Self::report_owner)
                            .unwrap_or_else(|| report_owner_from_host(host)),
                        output: String::new(),
                        result: None,
                        copied: None,
                        pending: None,
                    });
                }
                VncFooterAction::StopSession => {
                    if let Some(report) = current_report.as_ref() {
                        self.vnc_stop_confirm = Some(VncStopConfirm {
                            host: host.clone(),
                            key: key.clone(),
                            timeout,
                            display: detected_display.unwrap_or_else(|| self.vnc_display.max(1)),
                            pid: Self::report_pid(report),
                            owner: Self::report_owner(report),
                            copied: None,
                            output: String::new(),
                            result: None,
                        });
                    }
                }
                VncFooterAction::TestLogin => {
                    self.vnc_login_dialog = Some(VncLoginDialog {
                        host: host.clone(),
                        key: key.clone(),
                        config_path: config_path.to_path_buf(),
                        display: detected_display.unwrap_or_else(|| self.vnc_display.max(1)),
                        password: zeroize::Zeroizing::new(String::new()),
                        visible: false,
                        status: None,
                        pending: None,
                    });
                }
            }
        }

        if let Some((protocol, intent)) =
            requested_setup_action.or(requested_intent.map(|intent| (protocol, intent)))
        {
            if let Some((_, Ok(report), _)) =
                self.last.as_ref().filter(|(tested, _, _)| tested == &key)
            {
                if let Ok(plan) = setup_action_plan(host, report, protocol, intent) {
                    self.action_password.clear();
                    self.action_vnc_password.clear();
                    self.action_vnc_password_confirm.clear();
                    let plan_needs_sudo = plan.steps.iter().any(|step| step.needs_root);
                    self.action_review = Some(PendingAction {
                        host: host.clone(),
                        key: key.clone(),
                        protocol,
                        plan,
                        intent,
                        remove_desktop_confirmed: false,
                        needs_password: plan_needs_sudo
                            && report.uid != Some(0)
                            && report.passwordless_sudo != Some(true),
                        sudo_available: !plan_needs_sudo || report.uid == Some(0)
                            || report.sudo_available != Some(false),
                        password_attempts: 0,
                        focus_requested: false,
                        review_copied: None,
                        distro: report
                            .os_pretty_name
                            .clone()
                            .or_else(|| report.os_id.clone()),
                        os_id: report.os_id.clone(),
                        os_version: report.os_version.clone(),
                        prior_unit_active: report.service(protocol).unit_active,
                        prior_unit_enabled: report.service(protocol).unit_enabled,
                    });
                }
            }
        }

        if let Some(record) = requested_undo {
            if protocol == DesktopProtocol::Rdp {
                if let Some((_, Ok(report), _)) =
                    self.last.as_ref().filter(|(tested, _, _)| tested == &key)
                {
                    let service = report.service(protocol);
                    if report.init_system == Some(super::setup::model::InitSystem::Systemd)
                        && service.unit_present == Some(true)
                    {
                        if let Ok(plan) = super::setup::plan::build_restore_plan(
                            report,
                            record.prior_unit_active,
                            record.prior_unit_enabled,
                            service.unit_active,
                            service.unit_enabled,
                            service.configured_loopback,
                        ) {
                            self.action_password.clear();
                            self.action_review = Some(PendingAction {
                                host: host.clone(),
                                key: key.clone(),
                                protocol,
                                plan,
                                intent: super::setup::plan::Intent::RestoreState,
                                remove_desktop_confirmed: false,
                                needs_password: report.uid != Some(0)
                                    && report.passwordless_sudo != Some(true),
                                sudo_available: report.uid == Some(0)
                                    || report.sudo_available != Some(false),
                                password_attempts: 0,
                                focus_requested: false,
                                review_copied: None,
                                distro: report
                                    .os_pretty_name
                                    .clone()
                                    .or_else(|| report.os_id.clone()),
                                os_id: report.os_id.clone(),
                                os_version: report.os_version.clone(),
                                prior_unit_active: service.unit_active,
                                prior_unit_enabled: service.unit_enabled,
                            });
                        }
                    }
                }
            }
        }

        self.show_action_review(ui, &key, palette);
        self.show_vnc_session_dialog(ui, palette);
        self.show_vnc_stop_review(ui, palette);
        self.show_vnc_login_dialog(ui, palette);
        open_desktop
    }

}

include!("../../../shared/remote_desktop/probe/vnc_dialogs.rs");

include!("../../../shared/remote_desktop/probe/accordion.rs");

include!("../../../shared/remote_desktop/probe/action_review.rs");

include!("../../../shared/remote_desktop/probe/scan_state.rs");

include!("../../../shared/remote_desktop/probe/detection.rs");

include!("../../../shared/remote_desktop/probe/inventory.rs");

include!("../../../shared/remote_desktop/probe/status.rs");

include!("../../../shared/remote_desktop/probe/history.rs");

include!("../../../shared/remote_desktop/probe/handshake.rs");

include!("../../../shared/remote_desktop/probe/control.rs");

include!("../../../shared/remote_desktop/probe/tests.rs");
