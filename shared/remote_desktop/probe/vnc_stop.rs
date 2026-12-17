impl ServerDetection {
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
}
