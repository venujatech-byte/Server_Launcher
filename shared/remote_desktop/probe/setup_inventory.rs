fn show_setup_inventory(
    ui: &mut egui::Ui,
    host: &crate::config::SshRemoteHost,
    report: &super::setup::model::ServiceInventoryReport,
    palette: &crate::theme::ThemePalette,
    protocol: DesktopProtocol,
    busy: bool,
    request_scan: &mut bool,
    requested_action: &mut Option<(DesktopProtocol, super::setup::plan::Intent)>,
    manual_protocol: &mut Option<DesktopProtocol>,
) -> bool {
    use super::setup::{model::ServiceInventory, plan, registry};
    let service_status = |service: &ServiceInventory| match (service.installed, service.unit_active) {
        (_, Some(true)) => "Running",
        (Some(false), _) => "Not installed",
        (Some(true), Some(false)) => "Stopped or disabled",
        (Some(true), None) => "Installed",
        _ => "Unknown",
    };
    let file_status = |present| match present {
        Some(true) => "Startup file found for SSH user",
        Some(false) => "No startup file found at standard paths",
        None => "Unknown",
    };
    let session_status = |present, owned: Option<&String>| {
        if owned.is_some() {
            "Created by Server Launcher"
        } else {
            file_status(present)
        }
    };
    let windows = report.os_id.as_deref() == Some("windows");
    ui
        .vertical(|ui| {
            ui.set_width(ui.available_width());
            let mut open_manual = false;
            card_frame(palette, 2, 12.0).inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    egui::Frame::none()
                        .fill(palette.accent_subtle)
                        .rounding(Rounding::same(12.0))
                        .inner_margin(egui::Margin::same(10.0))
                        .show(ui, |ui| {
                            let logo = report.os_id.as_deref()
                                .and_then(|id| super::os_logo::texture(ui.ctx(), id));
                            if let Some(texture) = logo {
                                let size = egui::Vec2::splat(23.0);
                                ui.image((texture.id(), size));
                            } else {
                                ui.label(egui::RichText::new(crate::lucide::TERMINAL).size(15.0).color(palette.accent));
                            }
                        });
                    ui.vertical(|ui| {
                        let os = report.os_pretty_name.as_deref().or(report.os_id.as_deref())
                            .unwrap_or("Unknown operating system");
                        ui.label(egui::RichText::new(os).size(14.0).strong().color(palette.text_primary));
                        ui.weak(match registry::resolve(report) {
                            registry::Release::Listed => "Listed release · provisioning unverified",
                            registry::Release::Unsupported => "Unsupported or unlisted release",
                            registry::Release::Unknown => "Release could not be identified",
                        });
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(compact_tonal_button("Manual steps", palette.bg_button, palette.text_primary)).clicked() {
                            *manual_protocol = Some(protocol);
                            open_manual = true;
                        }
                        if ui.add_enabled(!busy, compact_tonal_button("Scan again", palette.bg_button, palette.text_primary)).clicked() {
                            *request_scan = true;
                        }
                    });
                });
                ui.add_space(4.0);
                let init = match report.init_system {
                    Some(super::setup::model::InitSystem::Systemd) => "systemd",
                    Some(super::setup::model::InitSystem::OpenRc) => "OpenRC",
                    Some(super::setup::model::InitSystem::Other) => "other init",
                    Some(super::setup::model::InitSystem::Unknown) | None => "init unknown",
                };
                let privilege = if windows {
                    match report.windows_admin {
                        Some(true) => "administrator",
                        Some(false) => "not administrator",
                        None => "admin unknown",
                    }
                } else {
                    match report.passwordless_sudo {
                        Some(true) => "passwordless sudo",
                        Some(false) => "sudo password required",
                        None => "sudo unknown",
                    }
                };
                ui.horizontal_wrapped(|ui| {
                    let package_manager = report.package_manager.as_deref().unwrap_or("Package manager unknown");
                    let version = report.os_version.as_deref().unwrap_or("Version unknown");
                    let user = report.user.as_deref().unwrap_or("unknown");
                    for (glyph, label) in [
                        (crate::lucide::PACKAGE, format!("{package_manager} · {version}")),
                        (crate::lucide::SETTINGS, init.to_owned()),
                        (crate::lucide::USER, format!("User: {user}")),
                        (crate::lucide::LOCK, privilege.to_owned()),
                    ] {
                        egui::Frame::none().fill(tier_fill(palette, 3))
                            .rounding(Rounding::same(999.0))
                            .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(format!("{glyph}  {label}"))
                                    .small().color(palette.text_secondary));
                            });
                    }
                });
            });
            let component = |ui: &mut egui::Ui, label: &str, status: &str, has_actions: bool,
                             actions: &mut dyn FnMut(&mut egui::Ui)| {
                let glyph = match label {
                    "Extra repositories" => crate::lucide::LAYERS,
                    "XFCE desktop" | "RDP desktop session" | "VNC desktop session" => crate::lucide::MONITOR,
                    "XRDP default TLS key" | "VNC password file" => crate::lucide::KEY,
                    "RDP audio" => crate::lucide::VOLUME_2,
                    _ => crate::lucide::SERVER,
                };
                let (marker, color) = match status {
                    "Running" | "Installed" | "Confirmed" | "Available" | "ssl-cert member"
                    | "X11 session entry found" | "Present · owner-only permissions" =>
                        (crate::lucide::CHECK, palette.success),
                    "Stopped" | "Stopped or disabled" | "Not installed" | "Not running" =>
                        (crate::lucide::CIRCLE_DOT, palette.warning),
                    _ => (crate::lucide::INFO, palette.text_muted),
                };
                ui.add_space(6.0);
                card_frame(palette, 2, 10.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                    let width = ui.available_width();
                    ui.set_width(width);
                    let wide = width >= 440.0;
                    let inline = has_actions && wide;
                    ui.horizontal_top(|ui| {
                        let label_width = width * if wide { 0.29 } else { 0.44 };
                        ui.allocate_ui_with_layout(
                            egui::vec2(label_width, 0.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_width(label_width);
                                ui.label(egui::RichText::new(glyph).size(15.0).color(palette.accent));
                                ui.add(egui::Label::new(egui::RichText::new(label).strong()).wrap());
                            },
                        );
                        let status_width = if inline { width * 0.31 } else { ui.available_width() };
                        ui.allocate_ui_with_layout(
                            egui::vec2(status_width, 0.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_width(status_width);
                                ui.label(egui::RichText::new(marker).color(color));
                                ui.add(egui::Label::new(egui::RichText::new(status)
                                    .color(palette.text_secondary)).wrap());
                            },
                        );
                        if inline {
                            actions(ui);
                        }
                    });
                    if has_actions && !inline {
                        ui.add_space(4.0);
                        actions(ui);
                    }
                });
            };
            let row = |ui: &mut egui::Ui, label: &str, status: &str| {
                component(ui, label, status, false, &mut |_| {});
            };
            let detail = |ui: &mut egui::Ui, version: Option<&str>, service: &str| {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(10.0);
                    ui.weak(format!("Version: {} · Service: {service}", version.unwrap_or("Unknown")));
                });
            };
            let mut manual_fallback_requested = false;
            let review_id = ui.id().with(("manual_uninstall_review", &host.id, protocol as u8));
            let mut uninstall_review = ui.data(|data| data.get_temp::<(String, bool)>(review_id));
            let mut action_row = |ui: &mut egui::Ui, label, status, protocol, actions: &[(&str, plan::Intent)]| {
                component(ui, label, status, true, &mut |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for &(label, intent) in actions {
                            let installed = match intent {
                                plan::Intent::InstallAndStart => report.service(protocol).installed == Some(true),
                                plan::Intent::InstallDesktop => report.has_xfce_session()
                                    || super::setup::ownership::owned_desktop_packages(host, report).is_ok_and(|packages| !packages.is_empty()),
                                plan::Intent::ConfigureSession => match protocol {
                                    DesktopProtocol::Rdp => report.rdp_session_file == Some(true) || report.rdp_session_owned.is_some(),
                                    DesktopProtocol::Vnc => report.vnc_session_file == Some(true) || report.vnc_session_owned.is_some(),
                                },
                                plan::Intent::InstallAudio => report.xrdp_audio_installed == Some(true),
                                _ => false,
                            };
                            if installed {
                                continue;
                            }
                            let absent = match intent {
                                plan::Intent::Uninstall => report.service(protocol).installed == Some(false),
                                plan::Intent::RemoveDesktop => {
                                    report.package_scan_complete == Some(true)
                                        && !report.has_xfce_session()
                                        && !report.installed_packages.iter().any(|package| {
                                            super::setup::model::XFCE_REMOVAL_PACKAGES.contains(&package.name.as_str())
                                        })
                                }
                                plan::Intent::RemoveSession => match protocol {
                                    DesktopProtocol::Rdp => report.rdp_session_file == Some(false) && report.rdp_session_owned.is_none(),
                                    DesktopProtocol::Vnc => report.vnc_session_file == Some(false) && report.vnc_session_owned.is_none(),
                                },
                                plan::Intent::RemoveAudio => report.xrdp_audio_installed == Some(false),
                                _ => false,
                            };
                            if absent {
                                continue;
                            }
                            let error = setup_action_plan(host, report, protocol, intent).err();
                            let desktop_removal = intent == plan::Intent::RemoveDesktop;
                            let manual_uninstall = error.is_some()
                                && (setup_manual_uninstall_available(report, protocol, intent)
                                    || (desktop_removal && report.has_xfce_session()));
                            let manual_guidance = error.is_some()
                                && ((label == "Install"
                                    && setup_install_missing(report, protocol, intent))
                                    || manual_uninstall);
                            let enabled = !busy && (error.is_none() || manual_guidance);
                            let destructive = matches!(label, "Uninstall" | "Disable" | "Delete XFCE settings");
                            let glyph = match label {
                                "Uninstall" | "Delete XFCE settings" => crate::lucide::TRASH,
                                "Install" | "Install EPEL" => crate::lucide::DOWNLOAD,
                                "Grant key access" | "Set password" => crate::lucide::KEY,
                                _ => crate::lucide::SETTINGS,
                            };
                            let button = ui.add_enabled(
                                enabled,
                                setup_button(
                                    if manual_uninstall { "Review uninstall" } else { label },
                                    glyph, destructive, enabled, palette,
                                ),
                            );
                            let button = if busy {
                                button.on_disabled_hover_ui(|ui| {
                                    setup_tooltip(ui, palette, "Setup is busy", "Wait for the scan or action to finish.");
                                })
                            } else if let Some(error) = error {
                                if manual_guidance {
                                    let title = if manual_uninstall { "Manual removal" } else { "Manual setup" };
                                    button.on_hover_ui(|ui| {
                                        setup_tooltip(ui, palette, title, &error);
                                    })
                                } else {
                                    button.on_disabled_hover_ui(|ui| {
                                        setup_tooltip(ui, palette, "Action unavailable", &error);
                                    })
                                }
                            } else if desktop_removal {
                                button.on_hover_ui(|ui| {
                                    setup_tooltip(ui, palette, "Review XFCE removal", "See the exact packages and commands before confirming.");
                                })
                            } else {
                                button
                            };
                            if button.clicked() {
                                if manual_uninstall {
                                    uninstall_review = setup_action_plan(host, report, protocol, intent)
                                        .err().map(|reason| (reason, desktop_removal));
                                } else if manual_guidance {
                                    manual_fallback_requested = true;
                                    *manual_protocol = Some(protocol);
                                } else {
                                    *requested_action = Some((protocol, intent));
                                }
                            }
                        }
                    });
                });
            };
            if windows {
                row(ui, "OpenSSH Server", report.windows_sshd_state.as_deref().unwrap_or("Unknown"));
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(10.0);
                    ui.weak("Status only · must be available before scanning");
                    open_manual |= ui.button("Setup instructions").clicked();
                });
                if protocol == DesktopProtocol::Rdp {
                    action_row(ui, "Remote Desktop", match (report.windows_home_edition, report.rdp.connection_enabled) {
                        (Some(true), _) => "This Windows edition cannot host RDP",
                        (_, Some(false)) => "Connections disabled",
                        _ => service_status(&report.rdp),
                    }, DesktopProtocol::Rdp, &[
                        ("Disable", plan::Intent::DisableWindowsRdp),
                    ]);
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(10.0);
                        ui.weak("Enable and start manually after confirming tunnel-only access");
                        open_manual |= ui.button("Enable instructions").clicked();
                    });
                    detail(ui, report.rdp.version.as_deref(), "TermService");
                    row(ui, "Network Level Authentication", match report.windows_rdp_nla {
                        Some(true) => "Enabled",
                        Some(false) => "Disabled",
                        None => "Unknown",
                    });
                    row(ui, "TermService startup", match report.rdp.unit_enabled {
                        Some(true) => "Automatic",
                        Some(false) => "Manual or disabled",
                        None => "Unknown",
                    });
                    row(ui, "RDP audio", "Native redirection");
                }
                if protocol == DesktopProtocol::Vnc {
                    row(ui, "VNC server", vnc_setup_status(report));
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(10.0);
                        ui.weak("Manual only · vendor installer");
                        if report.vnc.installed != Some(true) {
                            open_manual |= ui.button("Install instructions").clicked();
                        }
                        if report.vnc.installed != Some(false)
                            && ui.add_enabled(!busy, egui::Button::new("Review uninstall")).clicked()
                        {
                            uninstall_review = Some(("Use the confirmed TigerVNC vendor uninstaller on Windows.".into(), false));
                        }
                    });
                    detail(ui, report.vnc.version.as_deref(), report.vnc.windows_service.as_deref().unwrap_or("Unknown"));
                }
            } else {
                let package_actions = [
                    ("Install", plan::Intent::InstallAndStart),
                    ("Uninstall", plan::Intent::Uninstall),
                ];
                if report.package_manager.as_deref() == Some("dnf")
                    && matches!(report.os_id.as_deref(), Some("almalinux" | "rocky" | "centos" | "ol"))
                    && registry::resolve(report) == registry::Release::Listed
                {
                    action_row(ui, "Extra repositories", match report.enabled_extra_repositories.as_deref() {
                        Some("") => "No recognized extras enabled",
                        Some(repositories) => repositories,
                        None => "Unknown",
                    }, DesktopProtocol::Rdp, &[("Enable builder repo", plan::Intent::EnableBuilderRepository), ("Install EPEL", plan::Intent::InstallEpelRelease)]);
                }
                let xfce = report.has_xfce_session();
                let mut xfce_actions = vec![
                    ("Install", plan::Intent::InstallDesktop),
                    ("Uninstall", plan::Intent::RemoveDesktop),
                ];
                if report.xfce_settings_present == Some(true)
                    && report.xfce_removal_verified()
                {
                    xfce_actions.push(("Delete XFCE settings", plan::Intent::RemoveDesktopData));
                }
                let owned_desktop = super::setup::ownership::owned_desktop_packages(host, report)
                    .unwrap_or_default();
                action_row(ui, "XFCE desktop", if !owned_desktop.is_empty() { "App-installed package recorded" } else if xfce { "X11 session entry found" } else { "No XFCE X11 session entry found" }, DesktopProtocol::Rdp, &xfce_actions);
                if protocol == DesktopProtocol::Rdp {
                    action_row(ui, "xrdp server", match report.rdp.installed {
                        Some(true) => "Installed",
                        Some(false) => "Not installed",
                        None => "Unknown",
                    }, DesktopProtocol::Rdp, &package_actions);
                    detail(ui, report.rdp.version.as_deref(), match report.init_system {
                        Some(super::setup::model::InitSystem::Systemd) => "xrdp.service",
                        Some(super::setup::model::InitSystem::OpenRc) => "xrdp (OpenRC)",
                        _ => "Unknown",
                    });
                    if let Some(member) = report.xrdp_ssl_cert_member {
                        action_row(ui, "XRDP default TLS key", if member { "ssl-cert member" } else { "ssl-cert membership missing" },
                            DesktopProtocol::Rdp, &[("Grant key access", plan::Intent::GrantXrdpKeyAccess)]);
                    }
                    action_row(ui, "RDP desktop session", session_status(report.rdp_session_file, report.rdp_session_owned.as_ref()), DesktopProtocol::Rdp, &[("Install", plan::Intent::ConfigureSession), ("Uninstall", plan::Intent::RemoveSession)]);
                }
                let vnc_next_step = (protocol == DesktopProtocol::Vnc)
                    .then(|| tiger_vnc_setup_step(report))
                    .flatten();
                if protocol == DesktopProtocol::Vnc {
                    action_row(ui, "TigerVNC server", match report.vnc.installed {
                        Some(true) => "Installed",
                        Some(false) => "Not installed",
                        None => "Unknown",
                    }, DesktopProtocol::Vnc, &package_actions);
                    if let Some(version) = &report.vnc.version {
                        ui.weak(format!("Version: {version}"));
                    }
                    if let Some((label, intent)) = vnc_next_step {
                        action_row(ui, "TigerVNC setup", "Next step", DesktopProtocol::Vnc, &[(label, intent)]);
                    }
                    action_row(ui, "VNC desktop session", session_status(report.vnc_session_file, report.vnc_session_owned.as_ref()), DesktopProtocol::Vnc, &[("Install", plan::Intent::ConfigureSession), ("Uninstall", plan::Intent::RemoveSession)]);
                    let vnc_systemd_profile = ((matches!(
                        report.os_id.as_deref(),
                        Some("debian" | "ubuntu")
                    ) && report.package_manager.as_deref() == Some("apt"))
                        || (matches!(
                            report.os_id.as_deref(),
                            Some("fedora" | "almalinux" | "rocky" | "centos" | "ol")
                        ) && matches!(report.package_manager.as_deref(), Some("dnf" | "yum"))))
                        && report.init_system == Some(super::setup::model::InitSystem::Systemd)
                        && registry::resolve(report) == registry::Release::Listed;
                    let alpine_vnc_profile = report.os_id.as_deref() == Some("alpine")
                        && super::setup::plan::vnc_session_config_mode(report) == Some("rpm-xdg");
                    if vnc_systemd_profile || alpine_vnc_profile {
                        use super::setup::model::{VncLocalhostConfig, VncPasswordFileStatus};
                        action_row(
                            ui,
                            "VNC password file",
                            match report.vnc_password_file_status {
                                Some(VncPasswordFileStatus::Ready) => {
                                    "Present · owner-only permissions"
                                }
                                Some(VncPasswordFileStatus::Missing) => "Not set for this user",
                                Some(VncPasswordFileStatus::Unsafe) => "Needs manual review",
                                None => "Unknown",
                            },
                            DesktopProtocol::Vnc,
                            &[("Set password", plan::Intent::SetVncPassword)],
                        );
                        row(
                            ui,
                            "VNC config localhost",
                            match report.vnc_localhost_config {
                                Some(VncLocalhostConfig::Confirmed) => "Confirmed",
                                Some(VncLocalhostConfig::NotConfirmed) => "Not confirmed",
                                Some(VncLocalhostConfig::Unknown) | None => "Unknown",
                            },
                        );
                    }
                }
                if protocol == DesktopProtocol::Rdp {
                    action_row(ui, "RDP audio", match report.xrdp_audio_installed {
                        Some(true) if report.xrdp_audio_stack_mismatch() => "Module and SSH user sound server differ",
                        Some(true) if report.xrdp_audio_files_present == Some(true) => "Module installed · playback unverified",
                        Some(true) => "Package installed · module or startup files unconfirmed",
                        Some(false) if report.audio_stack.is_none() => "Module missing · sound server unknown",
                        Some(false) => "Module not installed",
                        None => "Module status unconfirmed",
                    }, DesktopProtocol::Rdp, &[("Install", plan::Intent::InstallAudio), ("Uninstall", plan::Intent::RemoveAudio)]);
                }
                if protocol == DesktopProtocol::Rdp
                    && report.rdp.installed == Some(true)
                    && report.xrdp_audio_installed != Some(true)
                    && plan::build_plan(report, DesktopProtocol::Rdp, plan::Intent::InstallAudio).is_err()
                {
                    if ui.button("RDP audio instructions").clicked() {
                        *manual_protocol = Some(DesktopProtocol::Rdp);
                        open_manual = true;
                    }
                }
            }
            open_manual |= manual_fallback_requested;
            if let Some((reason, desktop)) = &uninstall_review {
                let mut review_open = true;
                let (note, commands) = if *desktop {
                    (
                        "Log out of all XFCE sessions before removal. Review the package preview and keep SSH, XRDP, TigerVNC, and any desktop packages you still need.",
                        super::setup::manual::xfce_uninstall_commands(report),
                    )
                } else {
                    super::setup::manual::uninstall_instructions(report, protocol)
                };
                let title = if *desktop { "Review manual XFCE uninstall" } else { "Review manual uninstall" };
                let mut copied = None;
                egui::Window::new(title)
                    .id(review_id)
                    .order(Order::Foreground)
                    .collapsible(false)
                    .default_width(440.0)
                    .open(&mut review_open)
                    .show(ui.ctx(), |ui| {
                        ui.label(reason);
                        ui.label(note);
                        egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                            for (index, command) in commands.iter().enumerate() {
                                modal_code_block(ui, command, review_id.with(index), palette, &mut copied);
                            }
                        });
                        if ui.button("Manual steps").clicked() {
                            open_manual = true;
                            *manual_protocol = Some(protocol);
                        }
                    });
                if !review_open || open_manual {
                    uninstall_review = None;
                }
            }
            ui.data_mut(|data| {
                if let Some(reason) = uninstall_review {
                    data.insert_temp(review_id, reason);
                } else {
                    data.remove::<(String, bool)>(review_id);
                }
            });
            let service = report.service(protocol);
            let mut ports: Vec<_> = service.listeners.iter().map(|listener| listener.port).collect();
            ports.sort_unstable();
            ports.dedup();
            let port_status = if ports.is_empty() {
                if service.listener_scan_complete {
                    "No listener detected".to_owned()
                } else {
                    "Unknown".to_owned()
                }
            } else {
                ports.iter().map(u16::to_string).collect::<Vec<_>>().join(", ")
            };
            let port_label = match protocol {
                DesktopProtocol::Rdp => "RDP listening port",
                DesktopProtocol::Vnc => "VNC listening port",
            };
            let guidance_id = ui.id().with(("cloud_port_guidance", protocol as u8));
            let mut show_guidance = ui.data(|data| data.get_temp::<bool>(guidance_id)).unwrap_or(false);
            component(ui, port_label, &port_status, true, &mut |ui| {
                if ui.add(compact_tonal_button("Instructions", palette.bg_button, palette.text_primary)).clicked() {
                    show_guidance = true;
                }
            });
            if show_guidance {
                let ctx = ui.ctx().clone();
                let screen = ctx.screen_rect();
                let width = (screen.width() - 48.0).clamp(220.0, 400.0);
                let mut close = false;
                dialog_window("Cloud port instructions", guidance_id, palette, screen)
                    .default_width(width)
                    .min_width(width)
                    .max_width(width)
                    .frame(card_frame(palette, 1, 14.0))
                    .show(&ctx, |ui| {
                        apply_dialog_style(ui, palette);
                        kit::apply_text_styles(ui);
                        ui.set_width(width);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(crate::lucide::PLUG).size(16.0).color(palette.accent));
                            ui.label(egui::RichText::new("Cloud port instructions").size(15.0).strong());
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), 32.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    close |= dialog_button(ui, crate::lucide::X, "Close", palette).clicked();
                                },
                            );
                        });
                        ui.weak(format!("{port_label} · {port_status}"));
                        egui::ScrollArea::vertical()
                            .max_height((screen.height() - 130.0).clamp(100.0, 420.0))
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                status_card(ui, palette, crate::lucide::LOCK, "SSH tunnel", |ui| {
                                    ui.add(egui::Label::new("Allow your configured SSH port from a trusted source. Keep the desktop listener on localhost.").wrap());
                                });
                                status_card(ui, palette, crate::lucide::EXTERNAL_LINK, "Direct access on a private network", |ui| {
                                    ui.add(egui::Label::new("Allow inbound TCP to the desktop port from your client IP or private subnet. Confirm that the listener binds to the private interface and that the guest firewall permits the same traffic.").wrap());
                                    for (provider, detail, url) in [
                                        ("AWS EC2", "Security group inbound rules", "https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/changing-security-group.html"),
                                        ("Google Cloud", "VPC ingress firewall rule", "https://docs.cloud.google.com/firewall/docs/firewalls"),
                                        ("Microsoft Azure", "Network security group inbound rule", "https://learn.microsoft.com/en-us/azure/virtual-network/virtual-network-manage-nsg-arm-portal"),
                                        ("Oracle Cloud", "VNIC network security group ingress", "https://docs.oracle.com/en-us/iaas/Content/Network/Concepts/securityrules.htm"),
                                    ] {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.hyperlink_to(provider, url);
                                            ui.weak(detail);
                                        });
                                    }
                                });
                            });
                    });
                show_guidance = !close && !ctx.input(|input| input.key_pressed(egui::Key::Escape));
            }
            ui.data_mut(|data| data.insert_temp(guidance_id, show_guidance));
            open_manual
        })
        .inner
}
