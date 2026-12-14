fn host_detail_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    palette: &crate::theme::ThemePalette,
    tooltip: Option<&str>,
) {
    ui.horizontal_top(|ui| {
        ui.set_width(ui.available_width());
        ui.allocate_ui_with_layout(
            egui::vec2(96.0, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(96.0);
                ui.label(egui::RichText::new(label).small().color(palette.text_muted));
            },
        );
        ui.add_space(8.0);
        let response = ui
            .allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(egui::RichText::new(value).color(palette.text_primary))
                            .wrap(),
                    );
                },
            )
            .response;
        if let Some(text) = tooltip {
            response.on_hover_text(text);
        }
    });
}

fn footer_actions(
    report: Option<&super::setup::model::ServiceInventoryReport>,
    protocol: DesktopProtocol,
    checking: bool,
) -> Vec<(&'static str, Intent, bool)> {
    use super::setup::model::ServiceState::*;
    let Some(report) = report else {
        return vec![
            ("Restart", Intent::Restart, false),
            ("Start", Intent::Start, false),
        ];
    };
    let service = report.service(protocol);
    let state = service.state();
    let mut actions = match state {
        RunningSystemd | RunningManual => {
            vec![
                ("Restart", Intent::Restart, true),
                ("Stop", Intent::Stop, true),
            ]
        }
        InstalledStopped if protocol == DesktopProtocol::Rdp => vec![
            ("Start", Intent::Start, true),
            ("Restart", Intent::Restart, true),
        ],
        InstalledStopped => vec![("Start", Intent::Start, true)],
        Failed => vec![
            ("Start", Intent::Start, true),
            ("Restart", Intent::Restart, true),
        ],
        NotInstalled => vec![("Install", Intent::InstallAndStart, true)],
        Unknown => vec![
            ("Restart", Intent::Restart, false),
            ("Start", Intent::Start, false),
        ],
    };
    if checking && state != NotInstalled {
        actions = vec![
            ("Restart", Intent::Restart, false),
            ("Start", Intent::Start, false),
        ];
    }
    actions
}

fn show_host_details(
    ui: &mut egui::Ui,
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
    manual_copied: &mut Option<Instant>,
    palette: &crate::theme::ThemePalette,
) {
    use super::setup::model::InitSystem;
    let windows = report.os_id.as_deref() == Some("windows");
    status_card(ui, palette, crate::lucide::LAYERS, "Overview", |ui| {
        ui.columns(2, |columns| {
            columns[0].horizontal(|ui| {
                card_frame(palette, 3, 9.0)
                    .inner_margin(egui::Margin::same(8.0))
                    .show(ui, |ui| {
                        if let Some(logo) = report.os_id.as_deref()
                            .and_then(|id| super::os_logo::texture(ui.ctx(), id))
                        {
                            ui.image((logo.id(), egui::Vec2::splat(26.0)));
                        } else {
                            ui.label(crate::lucide::MONITOR);
                        }
                    });
                ui.vertical(|ui| {
                    let name = report.os_pretty_name.as_deref()
                        .or(report.os_id.as_deref())
                        .unwrap_or("Operating system unknown");
                    ui.add(egui::Label::new(egui::RichText::new(name).strong()).wrap());
                    if let Some(version) = report.os_version.as_deref() {
                        ui.weak(format!("Release {version}"));
                    }
                });
            });
            let init = match report.init_system {
                Some(InitSystem::Systemd) => "systemd",
                Some(InitSystem::OpenRc) => "OpenRC",
                Some(InitSystem::Other) => "Other",
                Some(InitSystem::Unknown) | None => "Unknown",
            };
            host_detail_row(&mut columns[1], "Init system", init, palette, None);
            if let Some(manager) = &report.package_manager {
                host_detail_row(&mut columns[1], "Packages", manager, palette, None);
            }
        });
    });
    let audio_status = match (protocol, report.xrdp_audio_installed) {
        (DesktopProtocol::Vnc, _) if windows => "SSH audio playback requires a Linux desktop host.",
        (DesktopProtocol::Vnc, _) => "Enable Play remote audio over SSH in the VNC profile. Use the same SSH and desktop account with PulseAudio or PipeWire.",
        (DesktopProtocol::Rdp, _) if report.os_id.as_deref() == Some("windows") => "Windows Remote Desktop manages audio through Windows settings and policy.",
        (_, Some(true)) if report.xrdp_audio_stack_mismatch() => "The installed module differs from the SSH user sound server. Check the XRDP desktop sound server or select SSH playback in the RDP profile.",
        (_, Some(true)) if report.xrdp_audio_files_present == Some(true) => "Module and startup entry found. Audio routing in the XRDP desktop still needs verification.",
        (_, Some(true)) => "Package installed. Module or startup files could not be confirmed. Check audio routing inside the XRDP desktop.",
        (_, Some(false)) if report.audio_stack.is_none() => "Module missing. Sound server unknown. Check the intended XRDP session in Manual steps.",
        (_, Some(false)) if report.xrdp_audio_candidate.is_some() => "The SSH user's sound server has a matching package candidate. See Setup for prerequisites.",
        (_, Some(false)) => "No matching module was found in the configured repositories.",
        _ => "The scan could not identify an active sound server and matching module. Use Manual Steps.",
    };
    status_card(ui, palette, crate::lucide::MONITOR, "Display & session", |ui| {
        ui.columns(2, |columns| {
            let desktops = &mut columns[0];
            if !windows {
                desktops.weak("Available X11 desktops");
                if report.desktop_sessions.is_empty() {
                    desktops.label("None detected");
                } else {
                    desktops.horizontal_wrapped(|ui| {
                        for session in &report.desktop_sessions {
                            egui::Frame::none()
                                .fill(tier_fill(palette, 3))
                                .rounding(Rounding::same(8.0))
                                .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                                .show(ui, |ui| { ui.label(session); });
                        }
                    });
                }
            }
            let audio = &mut columns[1];
            audio.label(format!("{}  Session audio", crate::lucide::VOLUME_2));
            audio.add(egui::Label::new(audio_status).wrap());
            if let Some(stack) = &report.audio_stack {
                audio.weak(format!("SSH user sound server · {stack}"));
            }
            if protocol == DesktopProtocol::Rdp && !windows && report.rdp.installed == Some(true) {
                audio.add(egui::Label::new("Play a test sound inside the intended XRDP desktop, then run these commands in that desktop's terminal. Check that the default sink is the XRDP sink and the test stream appears under that sink's index.").wrap());
                let commands = [
                    "pactl info".to_owned(),
                    "pactl get-default-sink".to_owned(),
                    "pactl list short sinks".to_owned(),
                    "pactl list short sink-inputs".to_owned(),
                ];
                show_manual_commands(audio, "Check the XRDP desktop audio route", &commands, manual_copied, palette);
            }
        });
    });
    if report.os_id.is_some() && !windows {
        status_card(ui, palette, crate::lucide::FILE_TEXT, "Startup files", |ui| {
            for (label, present) in [
                ("RDP startup file", report.rdp_session_file),
                ("VNC startup file", report.vnc_session_file),
            ] {
                let (status, confirmed) = match (report.uid, present) {
                    (Some(0), _) => ("Use a regular desktop user to check session files.", None),
                    (_, Some(true)) => ("Found for the SSH user. Session startup unverified.", Some(true)),
                    (_, Some(false)) => ("No startup file found at the usual paths.", None),
                    _ => ("Startup file status unknown.", None),
                };
                check_item(ui, label, confirmed, status, palette);
            }
        });
    }
    status_card(ui, palette, crate::lucide::CPU, "Resources", |ui| {
        for (icon, label, available, total, description) in [
            (crate::lucide::CPU, "Memory", report.available_memory_mb, report.total_memory_mb, "available"),
            (crate::lucide::HARD_DRIVE, "Disk", report.free_disk_mb, report.total_disk_mb, "free in home"),
        ] {
            ui.columns(2, |columns| {
                let value = available.map_or_else(
                    || "Unavailable".to_owned(),
                    |value| format!("{value} MiB {description}"),
                );
                columns[0].label(format!("{icon}  {label}"));
                columns[0].weak(value);
                if let (Some(available), Some(total)) = (available, total) {
                    if total > 0 && available <= total {
                        let fraction = available as f32 / total as f32;
                        columns[1].add(
                            egui::ProgressBar::new(fraction)
                                .desired_height(7.0)
                                .fill(palette.accent),
                        );
                        columns[1].weak(format!("{:.0}% of {:.2} GiB", fraction * 100.0, total as f64 / 1024.0));
                    }
                }
            });
        }
    });
    status_card(ui, palette, crate::lucide::LOCK, "Access", |ui| {
        if windows {
            host_detail_row(ui, "OpenSSH Server", report.windows_sshd_state.as_deref().unwrap_or("Unknown"), palette, None);
        } else {
            let sudo = match (report.sudo_available, report.passwordless_sudo) {
                (Some(true), Some(true)) => "Available without a password",
                (Some(true), _) => "Available · may require a password",
                (Some(false), _) => "Unavailable",
                (None, _) => "Unknown",
            };
            host_detail_row(ui, "sudo", sudo, palette, None);
        }
        for hint in &report.firewall_hints {
            let (label, tooltip) = friendly_firewall_hint(hint);
            host_detail_row(ui, "Firewall", label, palette, tooltip);
        }
        if let Some(Ok(info)) = report.handshake(protocol) {
            host_detail_row(ui, "Last check", &with_auth_notice_once(info), palette, None);
        }
    });
}
