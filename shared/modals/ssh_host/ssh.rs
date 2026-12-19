fn render_ssh_host_ssh_tab(
    ui: &mut egui::Ui,
    state: &mut SshHostModalState,
    palette: &ThemePalette,
    ctx: &Context,
    timeout_seconds: u32,
    testing: bool,
    saving: bool,
    legacy: bool,
    _action: &mut ModalAction,
) {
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
                        crate::file_picker::FileDialog::new().pick_file()
                    {
                        state.key_path =
                            path.to_string_lossy().to_string();
                    }
                }
            });

            ui.add_space(12.0);
            if legacy {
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
            } else {
                let response = kit::text_field(ui, &mut state.password, "New password (leave blank to keep saved password)", true, palette);
                let mut edit = egui::TextEdit::load_state(ui.ctx(), response.id).unwrap_or_default();
                edit.clear_undoer();
                egui::TextEdit::store_state(ui.ctx(), response.id, edit);
                if state.ssh_credential_ref.is_some() && kit::destructive_button(ui, "Forget saved SSH password", palette).clicked() {
                    state.ssh_credential_ref = None;
                    zeroize::Zeroize::zeroize(&mut state.password);
                    state.password.clear();
                }
                #[cfg(target_os = "linux")]
                if let Some(saved) = state.saved_host.as_ref() {
                    use crate::remote_desktop::credentials::DesktopProtocol;
                    ui.horizontal_wrapped(|ui| {
                        for (label, protocol, available) in [
                            ("View SSH password", None, saved.credential_ref.is_some()),
                            ("View RDP password", Some(DesktopProtocol::Rdp),
                                saved.rdp.as_ref().is_some_and(|profile| profile.credential_ref.is_some())),
                            ("View VNC password", Some(DesktopProtocol::Vnc),
                                saved.vnc.as_ref().is_some_and(|profile| profile.credential_ref.is_some())),
                        ] {
                            if available && kit::compact_button(ui, label, palette).clicked() {
                                *_action = ModalAction::RevealSavedPassword(saved.id.clone(), protocol);
                            }
                        }
                    });
                }
            }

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
                    launcher_core::runtime_work::spawn(move || {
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
