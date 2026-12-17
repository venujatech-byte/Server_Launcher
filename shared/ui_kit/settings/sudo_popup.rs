impl LauncherApp {
    pub(in crate::app) fn render_sudo_popup(
        &mut self,
        ctx: &Context,
        palette: &crate::theme::ThemePalette,
    ) {
        if !self.sudo_popup.open {
            return;
        }

        let unlock = WINDOWS_EDITION && matches!(
            self.sudo_popup.pending,
            Some(PendingSudoAction::UnlockSensorAccess)
        );
        let title = if unlock {
            "Unlock hardware sensors"
        } else {
            "Administrator Authentication"
        };
        let mut is_open = self.sudo_popup.open;
        let mut submit = false;
        let mut cancel = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let busy = self.sudo_popup.pending.as_ref().is_some_and(|action| {
            self.systemd_actions_in_flight
                .lock()
                .unwrap()
                .contains(&action.key(self.sudo_popup.host_id.as_deref()))
        });
        let screen = ctx.screen_rect();
        let window_id = egui::Id::new("sudo_auth_modal_dialog");
        let drag_offset = ctx
            .data(|d| d.get_temp::<egui::Vec2>(window_id.with("modal_drag_offset")))
            .unwrap_or_default();
        crate::modals::modal_backdrop(ctx, window_id);
        egui::Window::new(title)
            .id(window_id)
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .current_pos(screen.center() + drag_offset)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_width(420.0_f32.min((screen.width() - 48.0).max(0.0)))
            .frame(
                egui::Frame::none()
                    .fill(palette.bg_card)
                    .stroke(Stroke::new(1.0_f32, palette.border))
                    .rounding(Rounding::same(16.0))
                    .shadow(egui::epaint::Shadow {
                        offset: egui::vec2(0.0, 8.0),
                        blur: 24.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(160),
                    })
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0)),
            )
            .show(ctx, |ui| {
                crate::modals::render_modal_titlebar(ui, title, &mut is_open);
                ui.add_space(8.0);
                ui.add_space(4.0);

                if let Some(pending) = &self.sudo_popup.pending {
                    match pending {
                        PendingSudoAction::UnlockSensorAccess if WINDOWS_EDITION => {
                            ui.label(RichText::new("Read protected hardware metrics").size(15.0).strong().color(palette.text_primary));
                            ui.label(RichText::new("CPU package power, Intel GPU counters, and RAM module details depend on hardware support.").size(12.0).color(palette.text_secondary));
                        }
                        PendingSudoAction::UnlockSensorAccess => {}
                        PendingSudoAction::SetChargeLimit { battery, limit } => { ui.label(format!("Set battery {} charge limit to {}% on the selected host.", battery, limit)); }
                        PendingSudoAction::ServiceAction { unit, action, .. } => {
                            let act_color = match *action {
                                "start" => palette.success,
                                "stop" => palette.danger,
                                _ => palette.accent,
                            };
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Action:").size(12.0).color(palette.text_secondary));
                                ui.label(RichText::new(action.to_uppercase()).size(12.0).strong().color(act_color));
                                ui.label(RichText::new("on unit").size(12.0).color(palette.text_secondary));
                                ui.label(RichText::new(unit).size(12.0).strong().color(palette.text_primary));
                            });
                        }
                        PendingSudoAction::CreateService { def } => {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Create service:").size(12.0).color(palette.text_secondary));
                                ui.label(RichText::new(&def.name).size(12.0).strong().color(palette.text_primary));
                            });
                        }
                        PendingSudoAction::SaveUnitFile { path, .. } | PendingSudoAction::CreateDropIn { path, .. } | PendingSudoAction::ReadUnitFile { path, .. } => {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Access unit file:").size(12.0).color(palette.text_secondary));
                                ui.label(RichText::new(path).size(12.0).strong().color(palette.text_primary));
                            });
                        }
                        PendingSudoAction::ReadJournal { unit, .. } | PendingSudoAction::QueryEnabled { unit, .. } | PendingSudoAction::InspectUnit { unit, .. } => {
                            ui.label(RichText::new(format!("Read protected service data: {}", unit)).size(12.0).color(palette.text_primary));
                        }
                        PendingSudoAction::DeleteDropIn { path, .. } => {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Delete system drop-in:").size(12.0).color(palette.text_secondary));
                                ui.label(RichText::new(path).size(12.0).strong().color(palette.danger));
                            });
                        }
                    }
                }

                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("Administrator access is required on {}. Enter its sudo password:", self.sudo_popup.host_id.as_ref().and_then(|id| self.ssh_hosts.iter().find(|host| &host.id == id)).map(|host| host.name.as_str()).unwrap_or("this computer")))
                        .size(11.0)
                        .color(palette.text_muted),
                );

                ui.add_space(6.0);

                if let Some(err) = &self.sudo_popup.error {
                    Frame::none()
                        .fill(palette.bg_subtle)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(err).size(11.0).color(palette.danger));
                        });
                    ui.add_space(6.0);
                }

                ui.vertical(|ui| {
                    ui.label(RichText::new("Password").size(12.0).strong().color(palette.text_primary));
                    let edit = egui::TextEdit::singleline(&mut self.sudo_popup.password_input)
                        .password(true)
                        .hint_text("Enter sudo password")
                        .desired_width(ui.available_width());
                    let resp = ui.add_enabled(!busy, edit);
                    if self.sudo_popup.just_opened {
                        resp.request_focus();
                        self.sudo_popup.just_opened = false;
                    }
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        submit = true;
                    }
                });

                ui.add_space(6.0);
                ui.add_enabled(!busy, egui::Checkbox::new(&mut self.sudo_popup.remember_password, "Remember for this session"));

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.add(
                        egui::Button::new(RichText::new("Cancel").size(11.5).color(palette.text_secondary))
                            .fill(palette.bg_button)
                            .rounding(Rounding::same(4.0)),
                    ).clicked() {
                        cancel = true;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = if busy { "Checking…" } else if unlock { "Unlock sensors" } else { "Authenticate" };
                        let btn_auth = egui::Button::new(RichText::new(label).size(11.5).strong().color(palette.accent_text))
                            .fill(palette.accent)
                            .rounding(Rounding::same(7.0))
                            .min_size(egui::vec2(0.0, 28.0));
                        if ui.add_enabled(!busy && !self.sudo_popup.password_input.is_empty(), btn_auth).clicked() {
                            submit = true;
                        }
                        if busy { ui.spinner(); }
                    });
                });
            });

        if cancel || !is_open {
            self.sudo_popup.open = false;
            self.sudo_popup.pending = None;
            self.sudo_popup.host_id = None;
            self.sudo_popup.error = None;
            self.sudo_popup.password_input.clear();
        } else if submit && !busy {
            if let Some(pending) = self.sudo_popup.pending.clone() {
                self.execute_pending_sudo_action(pending);
            }
        }
    }
}
