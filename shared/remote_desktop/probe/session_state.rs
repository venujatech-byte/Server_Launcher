fn with_partial_progress(
    result: ActionResult,
    completed_steps: &[String],
    total_steps: usize,
) -> ActionResult {
    let Err(error) = result else {
        return result;
    };
    if completed_steps.is_empty() {
        return Err(error);
    }
    let progress = format!(
        "{}/{} approved step(s) completed: {}",
        completed_steps.len(),
        total_steps,
        completed_steps.join(", ")
    );
    if error.starts_with("Cancelled") {
        Err(format!("{error} Progress: {progress}."))
    } else {
        Err(format!("Partial completion ({progress}). {error}"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VncFooterAction {
    StartSession,
    RestartSession,
    StopSession,
    TestLogin,
}

enum VncSessionEvent {
    Output(String),
    Finished(Result<(), String>),
}

fn run_vnc_session_steps(
    host: crate::config::SshRemoteHost,
    timeout: Duration,
    steps: Vec<(&'static str, String)>,
    ctx: egui::Context,
) -> std::sync::mpsc::Receiver<VncSessionEvent> {
    let (sender, receiver) = std::sync::mpsc::channel();
    launcher_core::runtime_work::spawn(move || {
        let emit = |event| {
            let _ = sender.send(event);
            ctx.request_repaint();
        };
        let result = steps.into_iter().try_for_each(|(title, command)| {
            emit(VncSessionEvent::Output(title.to_owned()));
            let command = crate::remote::build_ssh_command(&host, &command);
            let secret = (!host.password.trim().is_empty()).then(|| host.password.trim());
            let output = super::setup::exec::output::run(command, timeout, &[], secret, |line| {
                emit(VncSessionEvent::Output(line));
            }).map_err(|error| format!("{title}: {error}"))?;
            if output.status.success() {
                Ok(())
            } else {
                Err(format!("{title} failed ({})", output.status))
            }
        });
        emit(VncSessionEvent::Finished(result));
    });
    receiver
}

fn poll_vnc_session_output(
    receiver: &std::sync::mpsc::Receiver<VncSessionEvent>,
    output: &mut String,
) -> Option<Result<(), String>> {
    loop {
        match receiver.try_recv() {
            Ok(VncSessionEvent::Output(line)) => {
                append_setup_output(output, &line);
                append_setup_output(output, "\n");
            }
            Ok(VncSessionEvent::Finished(result)) => return Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                return Some(Err("The VNC action ended unexpectedly.".into()));
            }
        }
    }
}

fn show_vnc_action_output(
    ui: &mut egui::Ui,
    id: egui::Id,
    output: &mut String,
    result: Option<&Result<(), String>>,
    palette: &crate::theme::ThemePalette,
) -> bool {
    match result {
        Some(Ok(())) => { ui.colored_label(palette.success, "Action completed"); }
        Some(Err(error)) => { ui.colored_label(palette.danger, error); }
        None => { ui.spinner(); }
    }
    let height = (ui.ctx().screen_rect().height() - 190.0).clamp(70.0, 190.0);
    show_setup_terminal(ui, id, output, height, palette);
    result.is_some() && kit::secondary_button(ui, "Close", palette).clicked()
}

struct VncSessionDialog {
    host: crate::config::SshRemoteHost,
    key: String,
    timeout: Duration,
    restart: bool,
    display: u8,
    resolution_idx: usize,
    depth_idx: usize,
    custom_res: Option<String>,
    prefill_note: bool,
    owner: String,
    output: String,
    result: Option<Result<(), String>>,
    copied: Option<Instant>,
    pending: Option<std::sync::mpsc::Receiver<VncSessionEvent>>,
}

struct VncLoginDialog {
    host: crate::config::SshRemoteHost,
    key: String,
    config_path: std::path::PathBuf,
    display: u8,
    password: zeroize::Zeroizing<String>,
    visible: bool,
    status: Option<Result<String, String>>,
    pending: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
}

struct VncStopConfirm {
    host: crate::config::SshRemoteHost,
    key: String,
    timeout: Duration,
    display: u8,
    pid: Option<u32>,
    owner: String,
    copied: Option<Instant>,
    output: String,
    result: Option<Result<(), String>>,
}

struct PendingAction {
    host: crate::config::SshRemoteHost,
    key: String,
    protocol: DesktopProtocol,
    plan: super::setup::plan::ActionPlan,
    intent: super::setup::plan::Intent,
    remove_desktop_confirmed: bool,
    needs_password: bool,
    sudo_available: bool,
    password_attempts: u8,
    focus_requested: bool,
    review_copied: Option<Instant>,
    distro: Option<String>,
    os_id: Option<String>,
    os_version: Option<String>,
    prior_unit_active: Option<bool>,
    prior_unit_enabled: Option<bool>,
}

#[derive(Default)]
pub(crate) struct ServerDetection {
    pending: Option<(String, std::sync::mpsc::Receiver<DetectionResult>)>,
    last: Option<(String, DetectionResult, Instant)>,
    history_cache: Option<(
        String,
        Result<Vec<super::setup::history::HistoryRecord>, String>,
    )>,
    action_review: Option<PendingAction>,
    action_password: zeroize::Zeroizing<String>,
    action_vnc_password: zeroize::Zeroizing<String>,
    action_vnc_password_confirm: zeroize::Zeroizing<String>,
    action_pending: Option<std::sync::mpsc::Receiver<super::setup::exec::ActionEvent>>,
    action_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    scan_window_open: bool,
    show_manual_instructions: bool,
    vnc_display: u8,
    vnc_depth_idx: usize,
    vnc_custom_res: Option<String>,
    vnc_session_dialog: Option<VncSessionDialog>,
    vnc_login_dialog: Option<VncLoginDialog>,
    vnc_stop_confirm: Option<VncStopConfirm>,
    vnc_stop_pending: Option<std::sync::mpsc::Receiver<VncSessionEvent>>,
    vnc_auth_result: Option<(String, Result<String, String>)>,
    manual_copied: Option<Instant>,
    manual_protocol: Option<DesktopProtocol>,
    manual_reference: Option<usize>,
    action_status: String,
    action_progress: Option<(usize, usize)>,
    action_logs: String,
    action_history_warning: Option<String>,
    action_result: Option<ActionResult>,
    unused_apt_packages: Vec<(String, bool)>,
    started_xrdp: Option<(String, u16, bool)>,
    desktop_sign_in_error: Option<String>,
    action_port_update: Option<(String, String, DesktopProtocol, Instant, Option<u16>)>,
    active_tab: ServiceTab,
}

/// Which body tab is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum ServiceTab {
    #[default]
    Status,
    HostDetails,
    Setup,
    ManualSteps,
    RecentChanges,
}

impl ServerDetection {
    pub(crate) fn action_running(&self) -> bool {
        self.action_pending.is_some()
    }

    pub(crate) fn dialog_open(&self) -> bool {
        self.action_review.is_some()
            || self.vnc_session_dialog.is_some()
            || self.vnc_login_dialog.is_some()
            || self.vnc_stop_confirm.is_some()
            || self.vnc_stop_pending.is_some()
    }

    /// Render only the compact service row: name, scan state and actions.
    /// The enable switch is rendered by the caller at the right of this strip.
    pub(crate) fn show_strip(
        &mut self,
        ui: &mut egui::Ui,
        host: &crate::config::SshRemoteHost,
        protocol: DesktopProtocol,
        timeout: Duration,
        palette: &crate::theme::ThemePalette,
    ) {
        let key = detection_key(host);
        let can_scan = !host.host.trim().is_empty() && !host.user.trim().is_empty();
        let has_current_result = self
            .last
            .as_ref()
            .is_some_and(|(tested, _, _)| tested == &key);
        let scan_failed = self.last.as_ref().is_some_and(|(tested, result, _)| tested == &key && result.is_err());
        let scan_partial = self.last.as_ref().is_some_and(|(tested, result, _)| {
            tested == &key && result.as_ref().is_ok_and(|report| report.scan_issue.is_some())
        });
        let checking = self.pending.is_some();

        let name = match protocol {
            DesktopProtocol::Rdp => "xrdp service",
            DesktopProtocol::Vnc => "TigerVNC service",
        };
        ui.add_sized(
            [112.0, 29.0],
            egui::Label::new(
                egui::RichText::new(name)
                    .size(12.0)
                    .strong()
                    .color(palette.text_primary),
            ),
        );
        ui.add_space(8.0);
        let action_width = if has_current_result && !self.scan_window_open {
            192.0
        } else {
            88.0
        };
        ui.allocate_ui_with_layout(
            egui::vec2(action_width, 29.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                if has_current_result && !self.scan_window_open {
                    if kit::compact_button(ui, "Open status", palette).clicked() {
                        self.scan_window_open = true;
                    }
                }
                let scan_enabled = can_scan && !checking && ui.is_enabled();
                let button = if !checking && (scan_failed || scan_partial) {
                    let (label, color) = if scan_failed { ("Scan failed", palette.danger) } else { ("Scan incomplete", palette.warning) };
                    compact_tonal_button(label, tonal_fill(palette.bg_card, color, 20.0), color)
                } else {
                    kit::compact_button_widget_enabled(
                        palette, if has_current_result { "Scan again" } else { "Scan" }, scan_enabled,
                    )
                };
                let scan_response = ui.add_enabled(scan_enabled, button).on_hover_text("Run the service scan again");
                kit::focus_ring(ui, palette, &scan_response, scan_response.rect, 10.0);
                if scan_response.clicked() {
                    self.scan_window_open = true;
                    self.show_manual_instructions = false;
                    self.start(host.clone(), key.clone(), timeout, ui.ctx().clone());
                }
            },
        );
        if checking {
            ui.spinner();
        }
    }
}
