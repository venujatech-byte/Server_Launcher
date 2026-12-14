pub fn render_ssh_host_modal(
    ctx: &Context,
    state: &mut SshHostModalState,
    palette: &ThemePalette,
    timeout_seconds: u32,
    desktop_defaults: &crate::config::RemoteDesktopSettings,
    config_path: &std::path::Path,
) -> ModalAction {
    if !state.open
        && (state.server_detection.action_running() || state.server_detection.dialog_open())
    {
        state.open = true;
    }
    if !state.open {
        state.pending_test = None;
        state.clear_desktop_passwords();
        return ModalAction::None;
    }

    if ctx.input(|i| i.key_pressed(Key::Escape))
        && !state.server_detection.action_running()
        && !state.server_detection.dialog_open()
    {
        state.open = false;
        state.pending_test = None;
        state.clear_desktop_passwords();
        return ModalAction::None;
    }

    if let Some(receiver) = &state.pending_test {
        use std::sync::mpsc::TryRecvError;
        state.test_result = match receiver.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Disconnected) => {
                Some(Err("SSH connection test ended unexpectedly.".into()))
            }
            Err(TryRecvError::Empty) => None,
        };
        if state.test_result.is_some() {
            state.pending_test = None;
        }
    }
    if let Some(receiver) = &state.pending_save {
        use std::sync::mpsc::TryRecvError;
        match receiver.try_recv() {
            Ok(Ok((host, staged))) => {
                state.open = state.is_edit;
                state.pending_save = None;
                return ModalAction::SaveSshHost(host, state.editing_id.clone(), staged);
            }
            Ok(Err(error)) => {
                state.pending_save = None;
                return ModalAction::NotifyError(format!("Save failed: {error}"));
            }
            Err(TryRecvError::Disconnected) => {
                state.pending_save = None;
                return ModalAction::NotifyError("The save operation ended unexpectedly.".into());
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    let saving = state.pending_save.is_some();
    let testing = state.pending_test.is_some();
    let parent_locked =
        state.server_detection.action_running() || state.server_detection.dialog_open();

    let mut action = ModalAction::None;
    let mut validation_error = None;
    let title = if state.is_edit {
        "Edit Remote PC"
    } else {
        "Add Remote PC"
    };

    let screen = ctx.screen_rect();
    let side_margin = kit::DIALOG_MARGIN;
    let modal_w = 470.0_f32.min((screen.width() - 2.0 * side_margin - 24.0).max(160.0));
    let max_h = 440.0_f32.min((screen.height() - 60.0).max(200.0));
    let mut window_open = state.open;
    let mut is_open = state.open;

    let dialog_id = egui::Id::new("add_edit_ssh_host_modal_window");
    modal_backdrop(ctx, dialog_id);
    Window::new(RichText::new(title).size(14.0).strong())
        .id(dialog_id)
        .order(if parent_locked {
            egui::Order::Middle
        } else {
            egui::Order::Foreground
        })
        .open(&mut window_open)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .min_width(modal_w)
        .max_width(modal_w)
        .min_height(max_h)
        .max_height(max_h)
        .default_pos(screen.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_size(egui::vec2(modal_w, max_h))
        .frame(kit::dialog_frame(palette))
        .show(ctx, |ui| {
            kit::apply_dialog_style(ui, palette);
            let column_width = modal_w;
            ui.set_width(column_width);
            ui.set_min_width(column_width);
            ui.set_max_width(column_width);

            let total_height = ui.available_height();
            let tab_height = 36.0;
            let footer_height = 58.0;
            let content_height = (total_height - tab_height - footer_height).max(80.0);

            ui.vertical(|ui| {
                ui.add_space(4.0);

                // Pinned segmented tab row.
                kit::segmented_track(palette)
                    .show(ui, |ui| {
                        ui.set_width(column_width - 8.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let tab_width = ((ui.available_width() - 12.0) / 4.0).max(0.0);
                            let detection_host = state.remote_detection_host();
                            for (tab, label) in [
                                (RemotePcTab::General, "General"),
                                (RemotePcTab::Ssh, "SSH"),
                                (RemotePcTab::Rdp, "RDP"),
                                (RemotePcTab::Vnc, "VNC"),
                            ] {
                                let active = state.tab == tab;
                                let response = kit::segmented_tab(ui, palette, tab_width, label, 0, active);
                                if response.clicked() {
                                    state.tab = tab;
                                    state.scroll_to_top = true;
                                    ctx.request_repaint();
                                }
                                let protocol = match tab {
                                    RemotePcTab::Rdp => Some(
                                        crate::remote_desktop::credentials::DesktopProtocol::Rdp,
                                    ),
                                    RemotePcTab::Vnc => Some(
                                        crate::remote_desktop::credentials::DesktopProtocol::Vnc,
                                    ),
                                    _ => None,
                                };
                                if let Some(indicator) = protocol.and_then(|protocol| {
                                    state.server_detection.indicator(&detection_host, protocol)
                                }) {
                                    let color = match indicator {
                                        "●" => palette.success,
                                        "◐" => palette.warning,
                                        "!" => palette.danger,
                                        _ => palette.text_muted,
                                    };
                                    ui.painter().circle_filled(
                                        response.rect.right_top()
                                            + egui::vec2(-8.0, 6.0),
                                        3.0,
                                        color,
                                    );
                                }
                            }
                        });
                    });

                ui.add_space(8.0);

                // Pinned content viewport: the only scrolling region.
                let viewport_rect = egui::Rect::from_min_size(
                    egui::pos2(ui.cursor().left() - side_margin, ui.cursor().top()),
                    egui::vec2(column_width + 2.0 * side_margin, content_height),
                );
                let content_clip = ui.clip_rect();
                ui.set_clip_rect(content_clip.expand2(egui::vec2(side_margin, 0.0)));
                let mut scroll_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(viewport_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                scroll_ui.set_clip_rect(ui.clip_rect().intersect(viewport_rect));
                let content_width = column_width;
                let reset_scroll = state.scroll_to_top;
                state.scroll_to_top = false;
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt("edit_remote_pc_content")
                    .scroll(egui::Vec2b::new(false, true))
                    .scroll_bar_visibility(
                        egui::containers::scroll_area::ScrollBarVisibility::AlwaysHidden,
                    )
                    .auto_shrink([false, false])
                    .max_height(content_height)
                    .min_scrolled_height(content_height);
                if reset_scroll {
                    scroll = scroll.vertical_scroll_offset(0.0);
                }
                let output = scroll.show(&mut scroll_ui, |ui| {
                            ui.set_width(column_width + 2.0 * side_margin);
                            ui.set_min_width(column_width + 2.0 * side_margin);
                            ui.set_max_width(column_width + 2.0 * side_margin);
                            ui.horizontal(|ui| {
                                ui.add_space(side_margin);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(content_width, 0.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                            ui.set_width(content_width);
                            ui.set_min_width(content_width);
                            ui.set_max_width(content_width);
                            ui.add_space(4.0);
                            if testing || saving || parent_locked {
                                ui.disable();
                            }

                            match state.tab {
                                RemotePcTab::General => {
                                    kit::strip_card(ui, palette, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("Auto-detect from ~/.ssh/config")
                                                    .size(11.0)
                                                    .color(palette.text_primary),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if kit::compact_button(
                                                        ui,
                                                        RichText::new("Scan Hosts").size(11.0),
                                                        palette,
                                                    )
                                                    .clicked()
                                                    {
                                                        let imported =
                                                            crate::remote::import_from_ssh_config();
                                                        if let Some(first) = imported.first() {
                                                            state.name = first.name.clone();
                                                            state.host = first.host.clone();
                                                            state.port_str = first.port.to_string();
                                                            state.user = first.user.clone();
                                                            state.key_path = first.key_path.clone();
                                                            state.test_result = Some(Ok(format!(
                                                                "Detected '{}' ({} hosts in ~/.ssh/config)",
                                                                first.name,
                                                                imported.len()
                                                            )));
                                                        } else {
                                                            state.test_result = Some(Err(
                                                                "No hosts found in ~/.ssh/config"
                                                                    .to_string(),
                                                            ));
                                                        }
                                                    }
                                                },
                                            );
                                        });
                                    });

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::SERVER,
                                        "Host details",
                                        |ui| {
                                            kit::field_label(ui, "Display Name", true, palette);
                                            kit::text_field(
                                                ui,
                                                &mut state.name,
                                                "e.g. Dev Cloud Server, Staging VPS",
                                                false,
                                                palette,
                                            );
                                            ui.add_space(12.0);
                                            kit::two_fields(
                                                ui,
                                                |ui| {
                                                    kit::field_label(
                                                        ui,
                                                        "Host / IP Address",
                                                        true,
                                                        palette,
                                                    );
                                                    kit::text_field(
                                                        ui,
                                                        &mut state.host,
                                                        "192.168.1.100 or vps.example.com",
                                                        false,
                                                        palette,
                                                    )
                                                },
                                                |ui| {
                                                    kit::field_label(ui, "Port", false, palette);
                                                    kit::text_field(
                                                        ui,
                                                        &mut state.port_str,
                                                        "22",
                                                        false,
                                                        palette,
                                                    )
                                                },
                                            );
                                            ui.add_space(12.0);
                                            // Non-obvious: this optional label was 11.5
                                            // before the restyle, unlike the 12px field labels.
                                            ui.label(
                                                RichText::new("Default Remote Directory (optional)")
                                                    .size(11.5)
                                                    .color(palette.text_secondary),
                                            );
                                            kit::text_field(
                                                ui,
                                                &mut state.remote_cwd,
                                                "/var/www or /home/ubuntu/app",
                                                false,
                                                palette,
                                            );
                                        },
                                    );
                                }
                                RemotePcTab::Ssh => {
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::PLUG,
                                        "Connection",
                                        |ui| {
                                            kit::two_fields(
                                                ui,
                                                |ui| {
                                                    kit::field_label(
                                                        ui,
                                                        "SSH Port",
                                                        true,
                                                        palette,
                                                    );
                                                    kit::text_field(
                                                        ui,
                                                        &mut state.port_str,
                                                        "22",
                                                        false,
                                                        palette,
                                                    )
                                                },
                                                |ui| {
                                                    kit::field_label(
                                                        ui,
                                                        "SSH Username",
                                                        true,
                                                        palette,
                                                    );
                                                    kit::text_field(
                                                        ui,
                                                        &mut state.user,
                                                        "ubuntu",
                                                        false,
                                                        palette,
                                                    )
                                                },
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::LOCK,
                                        "Authentication",
                                        |ui| {
                                            kit::field_label(
                                                ui,
                                                "SSH Private Key Path (optional if using agent/default)",
                                                false,
                                                palette,
                                            );
                                            ui.horizontal(|ui| {
                                                let browse_width = 108.0;
                                                let input_width =
                                                    (ui.available_width() - browse_width - 8.0)
                                                        .max(80.0);
                                                ui.allocate_ui_with_layout(
                                                    egui::vec2(input_width, 0.0),
                                                    egui::Layout::top_down(egui::Align::Min),
                                                    |ui| {
                                                        ui.set_width(input_width);
                                                        kit::text_field(
                                                            ui,
                                                            &mut state.key_path,
                                                            "e.g. ~/.ssh/id_ed25519 or /home/user/.ssh/id_rsa",
                                                            false,
                                                            palette,
                                                        );
                                                    },
                                                );
                                                ui.add_space(8.0);
                                                if kit::secondary_button(
                                                    ui,
                                                    RichText::new(format!(
                                                        "{} Browse...",
                                                        crate::lucide::FOLDER
                                                    ))
                                                    .size(11.0),
                                                    palette,
                                                )
                                                .clicked()
                                                {
                                                    if let Some(path) =
                                                        rfd::FileDialog::new().pick_file()
                                                    {
                                                        state.key_path =
                                                            path.to_string_lossy().to_string();
                                                    }
                                                }
                                            });

                                            ui.add_space(12.0);
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(
                                                        "SSH Password (optional if using key/agent)",
                                                    )
                                                    .size(12.0)
                                                    .strong()
                                                    .color(palette.text_secondary),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        let toggle = if state.show_password {
                                                            format!(
                                                                "{} Hide",
                                                                crate::lucide::EYE_OFF
                                                            )
                                                        } else {
                                                            format!("{} Show", crate::lucide::EYE)
                                                        };
                                                        if kit::compact_button(
                                                            ui,
                                                            toggle,
                                                            palette,
                                                        )
                                                        .clicked()
                                                        {
                                                            state.show_password =
                                                                !state.show_password;
                                                        }
                                                    },
                                                );
                                            });
                                            kit::text_field(
                                                ui,
                                                &mut state.password,
                                                "Enter SSH password (for password-based authentication)",
                                                !state.show_password,
                                                palette,
                                            );

                                            ui.add_space(12.0);
                                            kit::two_fields(
                                                ui,
                                                |ui| {
                                                    kit::switch(
                                                        ui,
                                                        &mut state.use_agent,
                                                        "Use local SSH agent authentication",
                                                        None,
                                                        palette,
                                                    )
                                                },
                                                |ui| {
                                                    kit::switch(
                                                        ui,
                                                        &mut state.strict_host_key,
                                                        "Strict host key check",
                                                        None,
                                                        palette,
                                                    )
                                                },
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::ZAP,
                                        "Test connection",
                                        |ui| {
                                            let test_enabled = !testing
                                                && !saving
                                                && !state.host.trim().is_empty();
                                            let ssh_status = if testing {
                                                kit::TestStatus::Checking
                                            } else {
                                                match state.test_result.clone() {
                                                    Some(Ok(message)) => {
                                                        kit::TestStatus::Success(message)
                                                    }
                                                    Some(Err(error)) => {
                                                        kit::TestStatus::Failure {
                                                        text: error.clone(),
                                                        tooltip: error,
                                                    }
                                                    }
                                                    None => kit::TestStatus::Untested,
                                                }
                                            };
                                            kit::test_status(
                                                ui,
                                                palette,
                                                RichText::new(format!(
                                                    "{} Test SSH Connection",
                                                    crate::lucide::ZAP
                                                ))
                                                .color(palette.accent)
                                                .into(),
                                                test_enabled,
                                                ssh_status,
                                                || {
                                                    let port = state
                                                        .port_str
                                                        .trim()
                                                        .parse::<u16>()
                                                        .unwrap_or(22);
                                                    let host_obj = crate::config::SshRemoteHost {
                                                        id: "test".to_string(),
                                                        name: state.name.clone(),
                                                        host: state.host.clone(),
                                                        port,
                                                        user: state.user.clone(),
                                                        key_path: state.key_path.clone(),
                                                        password: state.password.clone(),
                                                        credential_ref: None,
                                                        remote_cwd: state.remote_cwd.clone(),
                                                        use_agent: state.use_agent,
                                                        strict_host_key: state.strict_host_key,
                                                        rdp: state.rdp.clone(),
                                                        vnc: state.vnc.clone(),
                                                    };
                                                    let (sender, receiver) =
                                                        std::sync::mpsc::channel();
                                                    state.test_result = None;
                                                    state.pending_test = Some(receiver);
                                                    let ctx = ctx.clone();
                                                    std::thread::spawn(move || {
                                                        let _ = sender.send(
                                                            crate::remote::test_ssh_connection(
                                                                &host_obj,
                                                                timeout_seconds,
                                                            ),
                                                        );
                                                        ctx.request_repaint();
                                                    });
                                                },
                                            );
                                        },
                                    );
                                }
                                RemotePcTab::Rdp => {
                                    use crate::remote_desktop::credentials::DesktopProtocol;
                                    let protocol = DesktopProtocol::Rdp;
                                    let detection_host = state.remote_detection_host();
                                    let timeout = std::time::Duration::from_secs(u64::from(
                                        timeout_seconds.clamp(5, 120),
                                    ));
                                    let open_desktop = state.server_detection.show(
                                        ui,
                                        &detection_host,
                                        protocol,
                                        timeout,
                                        config_path,
                                        palette,
                                    );
                                    if let Some((port, loopback)) =
                                        state.server_detection.take_started_xrdp(&detection_host)
                                    {
                                        action = state.open_saved_desktop(protocol, Some((port, loopback)));
                                    } else if open_desktop {
                                        action = state.open_saved_desktop(protocol, None);
                                    }
                                    let mut notices = Vec::new();
                                    if let Some((port, verified_tunnel)) = state
                                        .server_detection
                                        .take_action_port_update(&detection_host, protocol)
                                    {
                                        let profile = state.rdp.get_or_insert_with(Default::default);
                                        if verified_tunnel {
                                            profile.tunnel_via_ssh = true;
                                        }
                                        profile.port = port;
                                        profile.port_auto = true;
                                        profile.port_manual = Some(false);
                                        notices.push(if verified_tunnel {
                                            format!("SSH tunnel enabled on verified RDP port {port}.")
                                        } else {
                                            format!("Port {port} applied from the post-action scan.")
                                        });
                                    }
                                    let configured_port =
                                        state.rdp.as_ref().map_or(3389, |profile| profile.port);
                                    if let Some(port) = state.server_detection.suggested_port(
                                        &detection_host,
                                        protocol,
                                        configured_port,
                                    ) {
                                        notices
                                            .push(format!("Detected RDP listener on port {port}."));
                                        let automatic = state.rdp.as_ref().is_none_or(|profile| {
                                            profile.port_manual != Some(true) && profile.gateway.trim().is_empty()
                                        });
                                        let use_response = !automatic && ui.button(format!("Use {port}")).clicked();
                                        if automatic || use_response {
                                            let profile =
                                                state.rdp.get_or_insert_with(Default::default);
                                            profile.port = port;
                                            profile.port_auto = true;
                                            profile.port_manual = Some(false);
                                            let updated_host = state.remote_detection_host();
                                            state.server_detection.retain_scan_after_port_edit(
                                                &detection_host, &updated_host, protocol,
                                            );
                                        }
                                    }

                                    kit::strip_card(ui, palette, |ui| {
                                        ui.horizontal(|ui| {
                                            state.server_detection.show_strip(
                                                ui,
                                                &detection_host,
                                                protocol,
                                                timeout,
                                                palette,
                                            );
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                ui.add_space(8.0);
                                                crate::remote_desktop::editor::rdp_enable_switch(ui, &mut state.rdp, desktop_defaults, palette);
                                            });
                                        });
                                        if detection_host.host.trim().is_empty()
                                            || detection_host.user.trim().is_empty()
                                        {
                                            kit::hint(ui, palette, "Enter the SSH host and username to scan.");
                                        }
                                        for notice in &notices { kit::status_line(ui, palette, notice); }
                                    });

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::SHIELD,
                                        "Connection & security",
                                        |ui| {
                                            crate::remote_desktop::editor::rdp_connection(
                                                ui,
                                                &mut state.rdp,
                                                desktop_defaults,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::LOCK,
                                        "Credentials",
                                        |ui| {
                                            crate::remote_desktop::editor::rdp_credentials(
                                                ui,
                                                &mut state.rdp,
                                                &mut state.rdp_password,
                                                palette,
                                            );
                                            ui.add_space(12.0);
                                            let request = if state
                                                .rdp
                                                .as_ref()
                                                .is_some_and(|profile| profile.enabled)
                                            {
                                                let (port, security, tunnel_via_ssh, gateway) = {
                                                    let profile = state.rdp.as_ref().unwrap();
                                                    (
                                                        profile.port,
                                                        profile.security,
                                                        profile.tunnel_via_ssh,
                                                        (!profile.gateway.trim().is_empty())
                                                            .then(|| profile.gateway.clone()),
                                                    )
                                                };
                                                if state.host.trim().is_empty() || port == 0 {
                                                    None
                                                } else {
                                                    let mut ssh_host = state.remote_detection_host();
                                                    ssh_host.password.clear();
                                                    Some(crate::remote_desktop::probe::ProbeRequest {
                                                        host: state
                                                            .host
                                                            .trim()
                                                            .trim_matches(['[', ']'])
                                                            .into(),
                                                        port,
                                                        protocol,
                                                        rdp_security: security,
                                                        ssh_host: Some(ssh_host),
                                                        tunnel_via_ssh,
                                                        gateway,
                                                        config_path: Some(config_path.to_owned()),
                                                    })
                                                }
                                            } else {
                                                None
                                            };
                                            state.rdp_probe.show(
                                                ui,
                                                request,
                                                "Enter the host and port first.",
                                                timeout,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::MONITOR,
                                        "Display & performance",
                                        |ui| {
                                            crate::remote_desktop::editor::rdp_display(
                                                ui,
                                                &mut state.rdp,
                                                desktop_defaults,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::KEYBOARD,
                                        "Input & sharing",
                                        |ui| {
                                            crate::remote_desktop::editor::rdp_input(
                                                ui,
                                                &mut state.rdp,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::FOLDER,
                                        "Devices & session",
                                        |ui| {
                                            crate::remote_desktop::editor::rdp_devices(
                                                ui,
                                                &mut state.rdp,
                                                palette,
                                            );
                                        },
                                    );
                                }
                                RemotePcTab::Vnc => {
                                    use crate::remote_desktop::credentials::DesktopProtocol;
                                    let protocol = DesktopProtocol::Vnc;
                                    let detection_host = state.remote_detection_host();
                                    let timeout = std::time::Duration::from_secs(u64::from(
                                        timeout_seconds.clamp(5, 120),
                                    ));
                                    let open_desktop = state.server_detection.show(
                                        ui,
                                        &detection_host,
                                        protocol,
                                        timeout,
                                        config_path,
                                        palette,
                                    );
                                    if open_desktop {
                                        action = state.open_saved_desktop(protocol, None);
                                    }
                                    let mut notices = Vec::new();
                                    if let Some((port, verified_tunnel)) = state
                                        .server_detection
                                        .take_action_port_update(&detection_host, protocol)
                                    {
                                        state.vnc_port_text = port.to_string();
                                        let profile =
                                            state.vnc.get_or_insert_with(Default::default);
                                        if verified_tunnel {
                                            profile.tunnel_via_ssh = true;
                                        }
                                        profile.port = port;
                                        profile.port_auto = true;
                                        profile.port_manual = Some(false);
                                        notices.push(if verified_tunnel {
                                            format!("SSH tunnel enabled on verified VNC port {port}.")
                                        } else {
                                            format!("Port {port} applied from the post-action scan.")
                                        });
                                    }
                                    let configured_port =
                                        state.vnc.as_ref().map_or(DEFAULT_VNC_PORT, |profile| profile.port);
                                    let displays =
                                        state.server_detection.vnc_displays(&detection_host);
                                    if displays.len() > 1 {
                                        notices.push("Detected displays:".to_owned());
                                        for display in &displays {
                                            let label = format!(
                                                "{} → {}{}",
                                                display.display,
                                                display.port,
                                                display.user.as_deref().map_or(
                                                    String::new(),
                                                    |user| format!(" · {user}")
                                                )
                                            );
                                            let display_response = ui.selectable_label(
                                                configured_port == display.port,
                                                label,
                                            );
                                            kit::focus_ring(
                                                ui,
                                                palette,
                                                &display_response,
                                                display_response.rect,
                                                10.0,
                                            );
                                            if display_response.clicked() {
                                                state.vnc_port_text = display.port.to_string();
                                                let profile =
                                                    state.vnc.get_or_insert_with(Default::default);
                                                profile.port = display.port;
                                                profile.port_auto = true;
                                                profile.port_manual = Some(false);
                                            }
                                        }
                                    } else if let Some(port) = state.server_detection.suggested_port(
                                        &detection_host,
                                        protocol,
                                        configured_port,
                                    ) {
                                        notices
                                            .push(format!("Detected VNC listener on port {port}."));
                                        let automatic = state.vnc.as_ref().is_none_or(|profile| {
                                            profile.port_manual != Some(true)
                                        });
                                        let use_response = !automatic && ui.button(format!("Use {port}")).clicked();
                                        if automatic || use_response {
                                            state.vnc_port_text = port.to_string();
                                            let profile =
                                                state.vnc.get_or_insert_with(Default::default);
                                            profile.port = port;
                                            profile.port_auto = true;
                                            profile.port_manual = Some(false);
                                            let updated_host = state.remote_detection_host();
                                            state.server_detection.retain_scan_after_port_edit(
                                                &detection_host, &updated_host, protocol,
                                            );
                                        }
                                    }

                                    kit::strip_card(ui, palette, |ui| {
                                        ui.horizontal(|ui| {
                                            state.server_detection.show_strip(ui, &detection_host, protocol, timeout, palette);
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                ui.add_space(8.0);
                                                crate::remote_desktop::editor::vnc_enable_switch(ui, &mut state.vnc, &state.host, desktop_defaults, palette);
                                            });
                                        });
                                        if detection_host.host.trim().is_empty()
                                            || detection_host.user.trim().is_empty()
                                        {
                                            kit::hint(ui, palette, "Enter the SSH host and username to scan.");
                                        }
                                        for notice in &notices { kit::status_line(ui, palette, notice); }
                                    });

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::PLUG,
                                        "Connection",
                                        |ui| {
                                            crate::remote_desktop::editor::vnc_connection(
                                                ui,
                                                &mut state.vnc,
                                                &mut state.vnc_port_text,
                                                &state.host,
                                                desktop_defaults,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::LOCK,
                                        "Credentials",
                                        |ui| {
                                            crate::remote_desktop::editor::vnc_credentials(
                                                ui,
                                                &mut state.vnc,
                                                &mut state.vnc_password,
                                                palette,
                                            );
                                            ui.add_space(12.0);
                                            let tunnel_via_ssh = if let Some(profile) = state
                                                .vnc
                                                .as_ref()
                                                .filter(|profile| profile.enabled)
                                            {
                                                Some(profile.tunnel_via_ssh)
                                            } else {
                                                None
                                            };
                                            let request = tunnel_via_ssh.and_then(|tunnel_via_ssh| {
                                                crate::remote_desktop::editor::vnc_port(
                                                    &state.vnc_port_text,
                                                    &state.host,
                                                )
                                                .filter(|_| !state.host.trim().is_empty())
                                                .map(|port| {
                                                    let mut ssh_host =
                                                        state.remote_detection_host();
                                                    ssh_host.password.clear();
                                                    crate::remote_desktop::probe::ProbeRequest {
                                                        host: state
                                                            .host
                                                            .trim()
                                                            .trim_matches(['[', ']'])
                                                            .into(),
                                                        port,
                                                        protocol,
                                                        rdp_security: Default::default(),
                                                        ssh_host: Some(ssh_host),
                                                        tunnel_via_ssh,
                                                        gateway: None,
                                                        config_path: Some(config_path.to_owned()),
                                                    }
                                                })
                                            });
                                            state.vnc_probe.show(
                                                ui,
                                                request,
                                                "Enter the host and a valid port or display first.",
                                                timeout,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::ACTIVITY,
                                        "Display & clipboard",
                                        |ui| {
                                            crate::remote_desktop::editor::vnc_display(
                                                ui,
                                                &mut state.vnc,
                                                desktop_defaults,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::SPARKLES,
                                        "Behavior",
                                        |ui| {
                                            crate::remote_desktop::editor::vnc_behavior(
                                                ui,
                                                &mut state.vnc,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::collapsible_card(
                                        ui,
                                        palette,
                                        crate::lucide::SLIDERS,
                                        "Advanced",
                                        &mut state.vnc_advanced_open,
                                        |ui| {
                                            crate::remote_desktop::editor::vnc_advanced(
                                                ui,
                                                &mut state.vnc,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::collapsible_card(
                                        ui,
                                        palette,
                                        crate::lucide::INFO,
                                        "Notes",
                                        &mut state.vnc_notes_open,
                                        |ui| {
                                            crate::remote_desktop::editor::vnc_notes(
                                                ui,
                                                palette,
                                            );
                                        },
                                    );
                                }
                            }

                            validation_error = if state.name.trim().is_empty()
                                || state.host.trim().is_empty()
                            {
                                Some("General: enter a display name and host address.")
                            } else if state
                                .port_str
                                .trim()
                                .parse::<u16>()
                                .ok()
                                .filter(|port| *port > 0)
                                .is_none()
                            {
                                Some("SSH: enter a port from 1 to 65535.")
                            } else if state.user.trim().is_empty() {
                                Some("SSH: enter a username.")
                            } else if state.rdp.as_ref().is_some_and(|profile| {
                                profile.enabled
                                    && (profile.port == 0
                                        || (!profile.same_username_as_ssh
                                            && profile.username.trim().is_empty())
                                        || (profile.resolution
                                            == crate::remote_desktop::profile::Resolution::Fixed
                                            && (!(1..=8192).contains(&profile.width)
                                                || !(1..=8192).contains(&profile.height))))
                            }) {
                                Some("RDP: check the port, username, and fixed resolution.")
                            } else if state.vnc.as_ref().is_some_and(|profile| {
                                profile.enabled
                                    && crate::remote_desktop::editor::vnc_port(
                                        &state.vnc_port_text,
                                        &state.host,
                                    )
                                    .is_none()
                            }) {
                                Some("VNC: enter a valid port or display for this host.")
                            } else {
                                None
                            };

                            if saving {
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new("Saving credentials…")
                                        .size(12.0)
                                        .color(palette.text_muted),
                                );
                            }
                        ui.add_space(20.0);
                                    },
                                );
                            });
                        });
                ui.allocate_space(egui::vec2(column_width, content_height));
                kit::paint_overlay_scrollbar(ui, palette, &output);
                ui.set_clip_rect(content_clip);

                ui.add_space(2.0);

                // Pinned footer: unchanged button styles, minus the SSH test controls.
                ui.vertical(|ui| {
                    if let Some(error) = validation_error {
                        ui.label(RichText::new(error).size(12.0).color(palette.danger));
                    } else if let Some(error) = state.server_detection.desktop_sign_in_error() {
                        ui.label(RichText::new(error).small().color(palette.warning));
                    } else {
                        ui.allocate_space(egui::vec2(ui.available_width(), 14.0));
                    }
                    ui.horizontal(|ui| {
                    if state.is_edit {
                        if let Some(id_to_del) = state.editing_id.clone() {
                            let del_btn = egui::Button::new(
                                RichText::new("Delete Host").size(11.5).color(palette.danger),
                            )
                            .fill(palette.danger_subtle);
                            let delete_response =
                                ui.add_enabled(!saving && !parent_locked, del_btn);
                            kit::focus_ring(ui, palette, &delete_response, delete_response.rect, 10.0);
                            if delete_response.clicked() {
                                action = ModalAction::DeleteSshHost(id_to_del);
                                state.open = false;
                            }
                            let desktop = match state.tab {
                                RemotePcTab::Rdp => Some((crate::remote_desktop::credentials::DesktopProtocol::Rdp, "Open RDP")),
                                RemotePcTab::Vnc => Some((crate::remote_desktop::credentials::DesktopProtocol::Vnc, "Open VNC")),
                                _ => None,
                            };
                            if let Some((protocol, label)) = desktop {
                                ui.add_enabled_ui(!saving && !parent_locked, |ui| {
                                    if kit::secondary_button(ui, label, palette)
                                        .on_hover_text("Open the saved connection profile")
                                        .clicked()
                                    {
                                        action = state.open_saved_desktop(protocol, None);
                                    }
                                });
                            }
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let save_btn = egui::Button::new(
                            RichText::new("Save Host")
                                .size(12.0)
                                .strong()
                                .color(palette.accent_text),
                        )
                        .fill(palette.accent)
                        .rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(95.0, 28.0));

                        let mut host_obj = state.host_for_save();
                        let save_response = ui.add_enabled(
                            !testing && !saving && !parent_locked && validation_error.is_none()
                                && state.has_changes(&host_obj),
                            save_btn,
                        );
                        kit::focus_ring(ui, palette, &save_response, save_response.rect, 8.0);
                        if save_response.clicked() {
                            if state.editing_id.is_none() {
                                host_obj.id = format!("ssh_{}", uuid_short());
                            }
                            host_obj.credential_ref = None;

                            if state.rdp_password.value.is_empty()
                                && state.vnc_password.value.is_empty()
                            {
                                action = ModalAction::SaveSshHost(
                                    host_obj,
                                    state.editing_id.clone(),
                                    Default::default(),
                                );
                                state.open = state.is_edit;
                                is_open = state.is_edit;
                            } else {
                                state.save_desktop_passwords(host_obj, ctx);
                            }
                        }

                        let cancel_btn = egui::Button::new(
                            RichText::new("Cancel")
                                .size(12.0)
                                .color(palette.text_secondary),
                        )
                        .fill(palette.bg_button)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(75.0, 28.0));
                        let cancel_response = ui.add_enabled(!parent_locked, cancel_btn);
                        kit::focus_ring(ui, palette, &cancel_response, cancel_response.rect, 8.0);
                        if cancel_response.clicked() {
                            state.open = false;
                            is_open = false;
                        }
                    });
                    });
                });

                ui.add_space(4.0);
            });
        });

    if parent_locked {
        is_open = true;
        window_open = true;
    }
    if !is_open || !window_open {
        state.open = false;
    }
    if !state.open {
        state.pending_test = None;
        state.clear_desktop_passwords();
    }
    action
}
