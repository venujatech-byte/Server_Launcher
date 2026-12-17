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
}
