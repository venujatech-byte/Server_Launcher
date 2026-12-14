impl ServerDetection {
    fn show_vnc_session_dialog(&mut self, ui: &mut egui::Ui, palette: &crate::theme::ThemePalette) {
        if self.vnc_session_dialog.is_none() {
            return;
        }
        let id = egui::Id::new("vnc_session_dialog");
        let ctx = ui.ctx().clone();
        let allow_cancel = self
            .vnc_session_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.pending.is_none());
        let mut cancel = false;
        let mut run = false;
        subdialog_backdrop(&ctx, id, palette, &mut cancel, allow_cancel);
        if let Some(dialog) = &mut self.vnc_session_dialog {
            if let Some(result) = dialog.pending.as_ref()
                .and_then(|receiver| poll_vnc_session_output(receiver, &mut dialog.output))
            {
                dialog.pending = None;
                dialog.result = Some(result);
                let (host, key, timeout) = (dialog.host.clone(), dialog.key.clone(), dialog.timeout);
                self.last = None;
                self.history_cache = None;
                self.start(host, key, timeout, ctx.clone());
            }
        }

        let screen = ctx.screen_rect();
        let width = (screen.width() - 40.0).clamp(220.0, 440.0);
        dialog_window(
            if self.vnc_session_dialog.as_ref().is_some_and(|dialog| dialog.restart) {
                "Restart session"
            } else {
                "Start a session"
            },
            id.with("window"),
            palette,
            screen,
        )
        // egui 0.29 places ComboBox popups on Foreground.
        .order(Order::Foreground)
        .default_width(width)
        .min_width(width)
        .max_width(width)
        .frame(card_frame(palette, 1, 14.0))
        .show(&ctx, |ui| {
            apply_dialog_style(ui, palette);
            kit::apply_text_styles(ui);
            ui.set_width(width);
            let Some(dialog) = self.vnc_session_dialog.as_mut() else {
                return;
            };
            ui.horizontal(|ui| {
                ui.strong(if dialog.restart { "Restart session" } else { "Start a session" });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = dialog_button(ui, crate::lucide::X, "Close", palette);
                    kit::focus_ring(ui, palette, &close, close.rect, 8.0);
                    if allow_cancel && close.clicked() {
                        cancel = true;
                    }
                });
            });
            if dialog.pending.is_some() || dialog.result.is_some() {
                cancel |= show_vnc_action_output(ui, id.with("output"), &mut dialog.output, dialog.result.as_ref(), palette);
                return;
            }
            if dialog.prefill_note {
                ui.weak("Could not read the running session settings. Defaults are shown.");
            }

            let resolutions: Vec<_> = VNC_RESOLUTIONS
                .iter()
                .enumerate()
                .map(|(index, &(label, _))| (index, label))
                .collect();
            let depths: Vec<_> = VNC_DEPTHS
                .iter()
                .enumerate()
                .map(|(index, &(label, _))| (index, label))
                .collect();
            let custom_index = VNC_RESOLUTIONS.len() - 1;
            ui.add_enabled_ui(allow_cancel, |ui| {
                ui.columns(3, |columns| {
                    kit::drag_field(
                        &mut columns[0], palette, "Display", &mut dialog.display,
                        1..=99, ":", false, None,
                    );
                    kit::select_field(
                        &mut columns[1], palette, "Resolution", &mut dialog.resolution_idx,
                        &resolutions, None,
                    );
                    kit::select_field(
                        &mut columns[2], palette, "Color depth", &mut dialog.depth_idx,
                        &depths, None,
                    );
                });
                if dialog.resolution_idx == custom_index {
                    kit::field_label(ui, "Custom resolution", false, palette);
                    kit::text_field(
                        ui, dialog.custom_res.get_or_insert_with(|| "1920x1080".to_owned()),
                        "1920x1080", false, palette,
                    );
                }
            });
            ui.weak("VNC listens on localhost through the SSH tunnel.");
            let command = vnc_session_command(dialog);
            if let Some(command) = &command {
                modal_code_block(ui, &format!("$ {command}"), id.with("preview"), palette, &mut dialog.copied);
            } else {
                ui.colored_label(palette.danger, "Use a display from :1 to :99 and a resolution from 320×240 to 8192×8192.");
            }
            let owner = dialog.owner.clone();
            ui.label(egui::RichText::new(format!("Runs as {owner}")).small().color(palette.text_muted));
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 28.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let cancel_btn = ui.add_enabled(
                        allow_cancel,
                        compact_tonal_button("Cancel", palette.bg_button, palette.text_primary),
                    );
                    kit::focus_ring(ui, palette, &cancel_btn, cancel_btn.rect, 8.0);
                    if allow_cancel && cancel_btn.clicked() {
                        cancel = true;
                    }
                    let run_label = if dialog.restart { "Restart VNC" } else { "▶  Start VNC" };
                    let run_btn = ui.add_enabled(
                        allow_cancel && command.is_some(),
                        compact_tonal_button(run_label, palette.accent, palette.accent_text),
                    );
                    kit::focus_ring(ui, palette, &run_btn, run_btn.rect, 8.0);
                    if run_btn.clicked() {
                        run = true;
                    }
                },
            );
        });
        if cancel && allow_cancel {
            self.vnc_session_dialog = None;
            return;
        }
        if run && allow_cancel {
            self.spawn_vnc_session(&ctx);
        }
    }

    fn spawn_vnc_session(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.vnc_session_dialog.as_mut() else {
            return;
        };
        let Some(command) = vnc_session_command(dialog) else {
            return;
        };
        let display = dialog.display;
        let steps: Vec<(&'static str, String)> = if dialog.restart {
            vec![
                (
                    "Stopping old session",
                    format!("vncserver -kill :{display} || true"),
                ),
                ("Starting new session", command),
            ]
        } else {
            vec![("Starting session", command)]
        };
        dialog.pending = Some(run_vnc_session_steps(dialog.host.clone(), dialog.timeout, steps, ctx.clone()));
    }

    fn show_vnc_login_dialog(&mut self, ui: &mut egui::Ui, palette: &crate::theme::ThemePalette) {
        if self.vnc_login_dialog.is_none() {
            return;
        }
        let id = egui::Id::new("vnc_login_dialog");
        let ctx = ui.ctx().clone();
        let results = self
            .vnc_login_dialog
            .as_ref()
            .and_then(|dialog| dialog.pending.as_ref())
            .map(|receiver| receiver.try_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        if let Some(result) = results.into_iter().last() {
            let key = self.vnc_login_dialog.as_ref().unwrap().key.clone();
            if let Some(dialog) = self.vnc_login_dialog.as_mut() {
                dialog.status = Some(result.clone());
                dialog.pending = None;
            }
            self.vnc_auth_result = Some((key, result));
        }

        let allow_cancel = self
            .vnc_login_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.pending.is_none());
        let mut cancel = false;
        let mut test = false;
        if allow_cancel && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        subdialog_backdrop(&ctx, id, palette, &mut cancel, allow_cancel);

        let width = (ctx.screen_rect().width() - 64.0).clamp(220.0, 440.0);
        dialog_window("Test VNC login", id.with("window"), palette, ctx.screen_rect())
            .default_height(0.0)
            .min_width(width)
            .max_width(width)
            .show(&ctx, |ui| {
                apply_dialog_style(ui, palette);
                ui.set_width(width);
                let Some(dialog) = self.vnc_login_dialog.as_mut() else {
                    return;
                };
                let pending = dialog.pending.is_some();
                let local_port = 5900u16.saturating_add(dialog.display as u16);

                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(crate::lucide::LOCK).size(17.0).color(palette.accent));
                    ui.label(egui::RichText::new("Test VNC login").size(17.0).strong());
                    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 28.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close = ui.add_enabled_ui(!pending, |ui| {
                            dialog_button(ui, crate::lucide::X, "Close", palette)
                        }).inner;
                        cancel |= close.clicked();
                    });
                });

                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(&dialog.host.name).size(12.0).color(palette.text_secondary));
                    ui.label(egui::RichText::new(format!("Display :{} · Local port {local_port}", dialog.display))
                        .monospace().small().color(palette.text_muted));
                });
                ui.add_space(10.0);

                ui.label(egui::RichText::new("VNC password").size(12.0).strong());
                let enter_pressed = ui.add_enabled_ui(!pending, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().interact_size.y = 26.0;
                        let eye_width = 30.0;
                        let field_width = (ui.available_width() - eye_width - ui.spacing().item_spacing.x).max(0.0);
                        let password = ui.add_sized(
                            [field_width, 26.0],
                            egui::TextEdit::singleline(&mut *dialog.password)
                                .password(!dialog.visible)
                                .hint_text(egui::RichText::new("Enter your VNC password").color(palette.text_muted)),
                        );
                        focus_lock(&ctx, &password, id.with("password_focus"), true);
                        let (icon, hint) = if dialog.visible {
                            (crate::lucide::EYE_OFF, "Hide password")
                        } else {
                            (crate::lucide::EYE, "Show password")
                        };
                        if ui.add(
                            compact_tonal_button(icon, palette.bg_input, palette.text_secondary)
                                .min_size(egui::vec2(eye_width, password.rect.height())),
                        ).on_hover_text(hint).clicked()
                        {
                            dialog.visible = !dialog.visible;
                        }
                        password.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    }).inner
                }).inner;
                ui.label(egui::RichText::new("Classic VNC passwords are limited to 8 bytes.")
                    .small().color(palette.text_muted));

                if pending || dialog.status.is_some() {
                    ui.add_space(6.0);
                    let (label, color, detail) = match &dialog.status {
                        Some(Ok(message)) => ("Login verified", palette.success, message.as_str()),
                        Some(Err(error)) => ("Login test failed", palette.danger, error.as_str()),
                        None => ("Testing login…", palette.accent, "Connecting through SSH and checking VNC authentication."),
                    };
                    egui::Frame::none()
                        .fill(tonal_fill(palette.bg_subtle, color, 9.0))
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::symmetric(12.0, 9.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                if pending {
                                    ui.add(egui::Spinner::new().size(13.0));
                                }
                                ui.label(egui::RichText::new(label).size(12.0).strong().color(color));
                            });
                            ui.label(egui::RichText::new(detail).size(11.5).color(palette.text_secondary));
                        });
                }

                ui.collapsing("Connection details", |ui| {
                    ui.label(egui::RichText::new(format!(
                        "SSH tunnel → 127.0.0.1:{local_port} → VNC authentication"
                    )).monospace().small().color(palette.text_muted));
                });
                ui.add_space(3.0);
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 28.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_test = !pending && !dialog.password.is_empty();
                    let test_btn = ui.add_enabled(
                        can_test,
                        egui::Button::new(egui::RichText::new(if pending { "Testing…" } else { "Test login" })
                            .strong().color(palette.accent_text))
                            .fill(palette.accent)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(8.0))
                            .min_size(egui::vec2(84.0, 28.0)),
                    );
                    test |= test_btn.clicked() || (can_test && enter_pressed);
                    let cancel_btn = ui.add_enabled_ui(!pending, |ui| {
                        dialog_button(ui, "Cancel", "Cancel", palette)
                    }).inner;
                    cancel |= cancel_btn.clicked();
                });
            });
        if cancel && allow_cancel {
            ctx.data_mut(|data| data.remove::<bool>(id.with("password_focus")));
            self.vnc_login_dialog = None;
            return;
        }
        if test && allow_cancel {
            self.spawn_vnc_login(&ctx);
        }
    }

    fn spawn_vnc_login(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.vnc_login_dialog.as_ref() else {
            return;
        };
        let host = dialog.host.clone();
        let config_path = dialog.config_path.clone();
        let password = dialog.password.clone();
        let port = 5900u16.saturating_add(dialog.display as u16);
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let dialog = self.vnc_login_dialog.as_mut().unwrap();
            dialog.status = None;
            dialog.pending = Some(rx);
            dialog.password.clear();
            dialog.visible = false;
        }
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result =
                super::vnc::authenticate_session(&host, Some(&config_path), port, &password);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn show_vnc_stop_review(&mut self, ui: &mut egui::Ui, palette: &crate::theme::ThemePalette) {
        if let (Some(receiver), Some(confirm)) = (&self.vnc_stop_pending, &mut self.vnc_stop_confirm) {
            if let Some(result) = poll_vnc_session_output(receiver, &mut confirm.output) {
                self.vnc_stop_pending = None;
                confirm.result = Some(result);
                let (host, key, timeout) = (confirm.host.clone(), confirm.key.clone(), confirm.timeout);
                self.last = None;
                self.history_cache = None;
                self.start(host, key, timeout, ui.ctx().clone());
            }
        }

        if self.vnc_stop_confirm.is_none() {
            return;
        }
        let id = egui::Id::new("vnc_stop_review");
        let ctx = ui.ctx().clone();
        let running = self.vnc_stop_pending.is_some();
        let mut cancel = false;
        let mut stop = false;
        if !running && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        subdialog_backdrop(&ctx, id, palette, &mut cancel, !running);

        let screen = ctx.screen_rect();
        let width = (screen.width() - 40.0).clamp(220.0, 440.0);
        dialog_window(
            "Stop VNC session",
            id.with("window"),
            palette,
            screen,
        )
        .default_width(width)
        .min_width(width)
        .max_width(width)
        .frame(card_frame(palette, 1, 14.0))
        .show(&ctx, |ui| {
            apply_dialog_style(ui, palette);
            kit::apply_text_styles(ui);
            ui.set_width(width);
            let Some(confirm) = self.vnc_stop_confirm.as_mut() else {
                return;
            };
            ui.horizontal(|ui| {
                ui.strong("Stop VNC session");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = dialog_button(ui, crate::lucide::X, "Close", palette);
                    focus_lock(&ctx, &close, id.with("close_focus"), false);
                    if !running && close.clicked() {
                        cancel = true;
                    }
                });
            });
            if running || confirm.result.is_some() {
                cancel |= show_vnc_action_output(ui, id.with("output"), &mut confirm.output, confirm.result.as_ref(), palette);
                return;
            }
            ui.add(
                egui::Label::new(egui::RichText::new(format!(
                    "Stopping display :{} will disconnect everyone currently using it.",
                    confirm.display
                )))
                .wrap(),
            );
            ui.add_space(8.0);
            let detail = match confirm.pid {
                Some(pid) => format!("PID {pid} · owned by {}", confirm.owner),
                None => format!("Owner {}", confirm.owner),
            };
            ui.label(
                egui::RichText::new(detail)
                    .small()
                    .color(palette.text_muted),
            );
            ui.add_space(8.0);
            let command = format!("$ vncserver -kill :{}", confirm.display);
            modal_code_block(
                ui,
                &command,
                id.with("command"),
                palette,
                &mut confirm.copied,
            );
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 28.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    cancel |= ui.add(compact_tonal_button("Cancel", palette.bg_button, palette.text_primary)).clicked();
                    stop |= ui.add(compact_tonal_button("■  Stop session", palette.danger, Color32::WHITE)).clicked();
                },
            );
        });
        if cancel && !running {
            self.vnc_stop_confirm = None;
            return;
        }
        if stop && !running {
            self.spawn_vnc_stop(&ctx);
        }
    }

    fn spawn_vnc_stop(&mut self, ctx: &egui::Context) {
        let Some(confirm) = self.vnc_stop_confirm.as_ref() else {
            return;
        };
        let steps = vec![("Stopping VNC session", format!("vncserver -kill :{}", confirm.display))];
        self.vnc_stop_pending = Some(run_vnc_session_steps(
            confirm.host.clone(), confirm.timeout, steps, ctx.clone(),
        ));
    }

    #[cfg(test)]
    fn valid_vnc_password(input: &zeroize::Zeroizing<String>) -> bool {
        let len = input.len();
        (6..=8).contains(&len)
    }

    fn report_owner(report: &super::setup::model::ServiceInventoryReport) -> String {
        report
            .vnc
            .displays
            .first()
            .and_then(|d| d.user.as_deref())
            .or(report.user.as_deref())
            .unwrap_or("unknown")
            .to_owned()
    }

    fn report_pid(report: &super::setup::model::ServiceInventoryReport) -> Option<u32> {
        report.vnc.listeners.first().and_then(|l| l.pid)
    }

    fn report_vnc_display(report: &super::setup::model::ServiceInventoryReport) -> Option<u8> {
        report
            .vnc
            .displays
            .first()
            .and_then(|d| d.display.strip_prefix(':'))
            .and_then(|n| n.parse::<u8>().ok())
    }
}
