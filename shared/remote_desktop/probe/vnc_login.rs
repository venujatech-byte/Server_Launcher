impl ServerDetection {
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
        launcher_core::runtime_work::spawn(move || {
            let result =
                super::vnc::authenticate_session(&host, Some(&config_path), port, &password);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
}
