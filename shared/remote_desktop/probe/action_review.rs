impl ServerDetection {
    fn show_action_review(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        palette: &crate::theme::ThemePalette,
    ) {
        let Some(action) = self
            .action_review
            .as_ref()
            .filter(|action| action.key == key)
        else {
            return;
        };
        let running = self.action_pending.is_some();
        let xfce_settings_only = action.intent == Intent::RemoveDesktopData
            && !action.plan.steps.iter().any(|step| step.id == "uninstall");
        let focus_once = !action.focus_requested;
        let destructive = is_destructive_intent(action.intent);
        let mut review_copied = action.review_copied;
        let mut remove_desktop_confirmed = action.remove_desktop_confirmed;
        let offer_rdp_stop_choices = action.intent == Intent::Stop
            && action.plan.steps.iter().any(|step| step.id == "end-xrdp-sessions");
        let reset_intent = if action.intent == Intent::RemoveDesktop {
            Intent::RemoveDesktopData
        } else {
            Intent::UninstallReset
        };
        let reset_plan = if matches!(action.intent, Intent::Uninstall | Intent::RemoveDesktop)
            && !action.plan.steps.iter().any(|step| step.id == "sign-out-xfce")
        {
            self.last.as_ref().and_then(|(tested, result, _)| {
                if tested != key {
                    return None;
                }
                let report = result.as_ref().ok()?;
                setup_action_plan(&action.host, report, action.protocol, reset_intent).ok()
            })
        } else {
            None
        };
        let offer_xfce_sign_out = matches!(action.intent, Intent::RemoveDesktop | Intent::RemoveDesktopData)
            && self.action_result.as_ref().is_some_and(|result| {
                result.as_ref().is_err_and(|error| error.contains("XFCE is still running"))
            })
            && self.last.as_ref().is_some_and(|(tested, result, _)| {
                tested == key && result.as_ref().is_ok_and(|report| {
                    report.scan_issue.is_none() && report.init_system == Some(super::setup::model::InitSystem::Systemd)
                })
            });
        let mut review_xfce_sign_out = false;
        let mut review_reset = false;
        let mut review_dependencies = None;
        let mut approve = false;
        let mut stop_rdp_only = false;
        let mut cancel = false;
        let mut cancel_after_step = false;
        let id = egui::Id::new(("service_action_review", key));
        let ctx = ui.ctx().clone();
        let confirmation_id = id.with("cancel-confirmation");
        let mut confirmation = ctx.data(|data| data.get_temp::<bool>(confirmation_id));
        if confirmation.is_none() && !running && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        subdialog_backdrop(&ctx, id, palette, &mut cancel, !running && confirmation.is_none());
        let screen = ctx.screen_rect();
        let width = (screen.width() - 56.0).clamp(220.0, 510.0);
        dialog_window("Review remote service action", id.with("window"), palette, screen)
            .interactable(confirmation.is_none())
            .min_width(width)
            .max_width(width)
            .frame(card_frame(palette, 1, 14.0))
            .show(&ctx, |ui| {
                apply_dialog_style(ui, palette);
                kit::apply_text_styles(ui);
                ui.spacing_mut().interact_size.y = 24.0;
                ui.set_width(width);
                let Some(action) = self.action_review.as_ref().filter(|action| action.key == key) else {
                    return;
                };
                ui.horizontal(|ui| {
                    egui::Frame::none()
                        .fill(palette.accent_subtle)
                        .rounding(Rounding::same(9.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(crate::lucide::MONITOR).size(18.0).color(palette.accent));
                        });
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(action.plan.summary).size(15.0).strong());
                        if let (Some(os), Some(version)) = (&action.os_id, &action.os_version) {
                            ui.weak(format!("{os} {version}"));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !running && dialog_button(ui, crate::lucide::X, "Close", palette).clicked() {
                            cancel = true;
                        }
                    });
                });
                ui.add_space(8.0);

                if running || self.action_result.is_some() {
                    ui.add_space(8.0);
                    if let Some(result) = &self.action_result {
                        match result {
                            Ok(_) => {
                                ui.colored_label(palette.success, "Action completed");
                            }
                            Err(error) => {
                                let (status, color) = if error.starts_with("Cancelled") {
                                    ("Action cancelled", palette.warning)
                                } else {
                                    ("Action failed", palette.danger)
                                };
                                ui.colored_label(color, status);
                                if let Some(hint) = action_error_hint(error) {
                                    ui.label(egui::RichText::new(hint).small());
                                }
                            }
                        }
                    } else {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.vertical(|ui| {
                                if let Some((completed, total)) = self.action_progress {
                                    if completed < total {
                                        ui.strong(format!("Step {} of {total}", completed + 1));
                                    } else {
                                        ui.strong("Verifying action");
                                    }
                                } else {
                                    ui.strong("Checking service state");
                                }
                                if !self.action_status.is_empty() {
                                    ui.weak(self.action_status.as_str());
                                }
                            });
                        });
                        if let Some((completed, total)) = self.action_progress.filter(|(_, total)| *total > 0) {
                            ui.add(egui::ProgressBar::new(completed as f32 / total as f32)
                                .desired_height(5.0)
                                .fill(palette.accent));
                        }
                    }
                    if let Some(error) = &self.desktop_sign_in_error {
                        ui.colored_label(palette.warning, error);
                    }
                    if let Some(warning) = &self.action_history_warning {
                        ui.colored_label(palette.warning, warning);
                    }
                    let offer_dependencies = self.action_result.as_ref().is_some_and(Result::is_ok)
                        && !self.unused_apt_packages.is_empty();
                    let output_height = if offer_dependencies {
                        (screen.height() - 305.0).clamp(65.0, 180.0)
                    } else {
                        (screen.height() - 170.0).clamp(90.0, 280.0)
                    };
                    show_setup_terminal(ui, id.with("logs"), &mut self.action_logs, output_height, palette);
                    if offer_dependencies {
                        status_card(ui, palette, crate::lucide::PACKAGE, "Remove unused dependencies?", |ui| {
                            ui.add(egui::Label::new("APT lists unused packages for the whole host. Select only packages you want to remove.").wrap());
                            egui::ScrollArea::vertical().id_salt(id.with("unused-packages"))
                                .max_height(90.0).auto_shrink([false, true]).show(ui, |ui| {
                                    for (package, selected) in &mut self.unused_apt_packages {
                                        ui.checkbox(selected, package.as_str());
                                    }
                                });
                            ui.horizontal_wrapped(|ui| {
                                let selected = self.unused_apt_packages.iter()
                                    .filter_map(|(package, selected)| selected.then(|| package.clone()))
                                    .collect::<Vec<_>>();
                                if ui.add_enabled(!selected.is_empty(), compact_tonal_button(
                                    "Review selected removal", palette.danger_subtle, palette.danger,
                                )).clicked() {
                                    review_dependencies = super::setup::plan::apt_dependency_removal(&selected);
                                }
                                if kit::secondary_button(ui, "Keep packages", palette).clicked() {
                                    self.unused_apt_packages.clear();
                                }
                            });
                        });
                    }
                    if offer_xfce_sign_out {
                        review_xfce_sign_out = ui.add(compact_tonal_button(
                            "Review XFCE sign-out", palette.danger_subtle, palette.danger,
                        )).clicked();
                    }
                    ui.add_space(6.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 30.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                        if running {
                            if kit::secondary_button(ui, "■  Cancel after step", palette).clicked() {
                                cancel_after_step = true;
                            }
                        } else if kit::secondary_button(ui, "Close", palette).clicked() {
                            cancel = true;
                        }
                    });
                    return;
                }

                if action.intent == Intent::RemoveUnusedAptDependencies {
                    show_setup_terminal(ui, id.with("logs"), &mut self.action_logs, 95.0, palette);
                }
                let commands: Vec<Result<String, String>> = action
                    .plan
                    .steps
                    .iter()
                    .map(|step| {
                        super::setup::exec::command_for_step(
                            step,
                            action.host.user == "root",
                            action.needs_password,
                        )
                    })
                    .collect();
                let credentials_height = if action.needs_password { 54.0 } else { 26.0 }
                    + if action.intent == Intent::SetVncPassword { 100.0 } else { 0.0 };
                let footer_height = credentials_height
                    + if matches!(action.intent, Intent::RemoveDesktop | Intent::RemoveDesktopData) { 58.0 } else { 0.0 }
                    + if offer_rdp_stop_choices { 76.0 } else { 42.0 }
                    + if self.action_status.starts_with("Sudo password was rejected") { 22.0 } else { 0.0 };
                let prior_output_height = if action.intent == Intent::RemoveUnusedAptDependencies { 135.0 } else { 0.0 };
                let steps_height = (screen.height() - 132.0 - footer_height - prior_output_height).clamp(60.0, 310.0);
                card_frame(palette, 2, 10.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt(id.with("steps"))
                        .max_height(steps_height)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if offer_rdp_stop_choices {
                                ui.colored_label(
                                    palette.warning,
                                    "Stopping RDP + desktop sessions signs out active and disconnected XRDP desktops registered with systemd. Unsaved work may be lost.",
                                );
                                ui.weak("Stop RDP only stops the listener. The host’s service dependencies can also stop the session manager.");
                            }
                            if let Some((_, Ok(report), _)) =
                                self.last.as_ref().filter(|(tested, _, _)| tested == key)
                            {
                                let port = report.service(action.protocol).configured_port.unwrap_or(
                                    if action.protocol == DesktopProtocol::Rdp { 3389 } else { 5901 },
                                );
                                if let Some(instructions) = super::setup::manual::instructions(report, action.protocol, port) {
                                    ui.collapsing("Manual guidance", |ui| {
                                        ui.label(&instructions.note);
                                        if action.intent == Intent::InstallAndStart {
                                            show_manual_commands(ui, "Install manually", &instructions.install, &mut review_copied, palette);
                                        }
                                        show_manual_commands(ui, "Verify", &instructions.verify, &mut review_copied, palette);
                                    });
                                }
                            }
                            for (idx, step) in action.plan.steps.iter().enumerate() {
                                card_frame(palette, 2, 10.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal_top(|ui| {
                                        let badge_color = if destructive { palette.danger } else { palette.accent };
                                        egui::Frame::none()
                                            .fill(tonal_fill(palette.bg_card, badge_color, 22.0))
                                            .rounding(Rounding::same(6.0))
                                            .inner_margin(egui::Margin::symmetric(7.0, 4.0))
                                            .show(ui, |ui| {
                                                ui.label(egui::RichText::new(format!("{:02}", idx + 1))
                                                    .small().strong().color(badge_color));
                                            });
                                        ui.label(
                                            egui::RichText::new(step.title)
                                                .strong()
                                                .color(palette.text_primary),
                                        );
                                    });
                                    if offer_rdp_stop_choices && step.id != "stop" {
                                        ui.weak("Stop RDP + desktop sessions only");
                                    }
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new(step.effect)
                                            .small()
                                            .color(palette.text_secondary),
                                    );
                                    ui.label(
                                        egui::RichText::new(format!("↩ {}", step.undo_note))
                                            .small()
                                            .color(palette.text_muted),
                                    );
                                    ui.add_space(6.0);
                                    if let Some(script) = super::setup::exec::reviewed_powershell(step) {
                                        ui.collapsing("PowerShell script", |ui| {
                                            modal_code_block(ui, script, id.with(("powershell", idx)), palette, &mut review_copied);
                                        });
                                    }
                                    match &commands[idx] {
                                        Ok(command) if command.contains('\n') => {
                                            ui.collapsing("View command", |ui| {
                                                modal_code_block(ui, command, id.with(("command", idx)), palette, &mut review_copied);
                                            });
                                        }
                                        Ok(command) => modal_code_block(
                                            ui,
                                            command,
                                            id.with(("command", idx)),
                                            palette,
                                            &mut review_copied,
                                        ),
                                        Err(error) => {
                                            ui.colored_label(palette.danger, error.as_str());
                                        }
                                    }
                                });
                                if idx + 1 < action.plan.steps.len() {
                                    ui.add_space(8.0);
                                }
                            }
                            if !action.plan.warnings.is_empty() {
                                ui.add_space(6.0);
                                egui::Frame::none()
                                    .fill(tonal_fill(palette.bg_card, palette.warning, 14.0))
                                    .rounding(Rounding::same(8.0))
                                    .inner_margin(egui::Margin::same(8.0))
                                    .show(ui, |ui| {
                                        for warning in &action.plan.warnings {
                                            ui.add(egui::Label::new(
                                                egui::RichText::new(format!("⚠  {warning}")).small().color(palette.warning),
                                            ).wrap());
                                        }
                                    });
                            }
                        });
                });

                ui.add_space(8.0);
                card_frame(palette, 2, 10.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if matches!(action.intent, Intent::RemoveDesktop | Intent::RemoveDesktopData) {
                        ui.add_space(6.0);
                        ui.checkbox(
                            &mut remove_desktop_confirmed,
                            if xfce_settings_only {
                                "I want to delete this SSH user’s XFCE settings."
                            } else {
                                "I reviewed the XFCE packages and understand this can remove the host’s desktop."
                            },
                        );
                    }

                    // — sudo / password section —
                    if !action.sudo_available {
                        ui.colored_label(
                            palette.danger,
                            "sudo is not available for this SSH user. Use the manual instructions.",
                        );
                    } else if action.needs_password {
                        ui.label(
                            egui::RichText::new(format!(
                                "{}  Administrator password · attempt {}/3",
                                crate::lucide::LOCK,
                                action.password_attempts + 1
                            ))
                            .size(12.0),
                        );
                        let password_palette = crate::theme::ThemePalette {
                            accent: palette.text_muted,
                            ..palette.clone()
                        };
                        let password_resp = kit::text_field(
                            ui,
                            &mut self.action_password,
                            "Enter sudo password…",
                            true,
                            &password_palette,
                        );
                        focus_lock(
                            &ctx,
                            &password_resp,
                            id.with("password_focus"),
                            focus_once && self.action_password.is_empty(),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new("✓ No administrator password required for this action.")
                                .small()
                                .weak(),
                        );
                    }

                    if action.intent == Intent::SetVncPassword {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("TigerVNC uses the first eight password characters; enter 6–8 printable ASCII characters.").small());
                        ui.add(egui::TextEdit::singleline(&mut *self.action_vnc_password)
                            .password(true).hint_text("New VNC password…").desired_width(f32::INFINITY));
                        ui.add(egui::TextEdit::singleline(&mut *self.action_vnc_password_confirm)
                            .password(true).hint_text("Confirm VNC password…").desired_width(f32::INFINITY));
                        if !self.action_vnc_password.is_empty()
                            && !super::setup::plan::valid_vnc_password(&self.action_vnc_password)
                        {
                            ui.colored_label(palette.danger, "Use 6–8 printable ASCII characters.");
                        } else if !self.action_vnc_password_confirm.is_empty()
                            && self.action_vnc_password != self.action_vnc_password_confirm
                        {
                            ui.colored_label(palette.danger, "The passwords do not match.");
                        }
                    }

                    if self.action_status.starts_with("Sudo password was rejected") {
                        ui.add_space(2.0);
                        ui.colored_label(palette.danger, &self.action_status);
                    }

                    if offer_rdp_stop_choices {
                        let can_stop = action.sudo_available
                            && (!action.needs_password || !self.action_password.is_empty());
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            let listener_only = ui.add_enabled(
                                can_stop && commands.first().is_some_and(Result::is_ok),
                                compact_tonal_button("Stop RDP only", tier_fill(palette, 3), palette.text_primary),
                            );
                            if listener_only.clicked() {
                                stop_rdp_only = true;
                                approve = true;
                            }
                            let all = ui.add_enabled(
                                can_stop && commands.iter().all(Result::is_ok),
                                compact_tonal_button("Stop RDP + desktop sessions", palette.danger_subtle, palette.danger),
                            );
                            if all.clicked() {
                                approve = true;
                            }
                            if kit::secondary_button(ui, "Cancel", palette).clicked() {
                                cancel = true;
                            }
                        });
                        return;
                    }

                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 28.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            let cancel_btn = ui.add(compact_tonal_button("Cancel", palette.bg_button, palette.text_primary));
                            if cancel_btn.clicked() {
                                cancel = true;
                            }
                            let can_run = action.sudo_available
                                && commands.iter().all(Result::is_ok)
                                && (!matches!(action.intent, Intent::RemoveDesktop | Intent::RemoveDesktopData) || remove_desktop_confirmed)
                                && (!action.needs_password || !self.action_password.is_empty())
                                && (action.intent != Intent::SetVncPassword
                                    || (super::setup::plan::valid_vnc_password(&self.action_vnc_password)
                                        && self.action_vnc_password == self.action_vnc_password_confirm));
                            if reset_plan.is_some() {
                                review_reset = ui.add(compact_tonal_button(
                                    "Uninstall & Delete Data",
                                    palette.danger_subtle,
                                    palette.danger,
                                )).on_hover_text("Review the package removal and cleanup commands before confirming.").clicked();
                            }
                            let run_fill = if destructive { palette.danger } else { palette.accent };
                            let run_text = if destructive { Color32::WHITE } else { palette.accent_text };
                            let run_btn = ui.add_enabled(
                                can_run,
                                compact_tonal_button(
                                    match action.intent {
                                        Intent::RemoveDesktop | Intent::RemoveDesktopData
                                            if action.plan.steps.iter().any(|step| step.id == "sign-out-xfce") =>
                                        {
                                            "Sign out and uninstall"
                                        }
                                        Intent::Uninstall | Intent::RemoveDesktop if reset_plan.is_some() => "Uninstall",
                                        Intent::Uninstall | Intent::RemoveDesktop => "Confirm uninstall",
                                        Intent::RemoveDesktopData if xfce_settings_only => "Confirm settings deletion",
                                        Intent::UninstallReset | Intent::RemoveDesktopData => "Confirm uninstall & delete data",
                                        Intent::RemoveUnusedAptDependencies => "Remove selected packages",
                                        _ if destructive => "Run destructive action",
                                        _ => "▶  Run",
                                    },
                                    run_fill,
                                    run_text,
                                ),
                            );
                            focus_lock(&ctx, &run_btn, id.with("run_focus"), focus_once && can_run && !destructive && !action.needs_password);
                            if run_btn.clicked() {
                                approve = true;
                            }
                        },
                    );
                });
            });
        if cancel_after_step || cancel {
            confirmation = Some(cancel_after_step);
        }
        let (cancel, cancel_after_step) = confirm_action_cancel(
            &ctx, confirmation_id, palette, screen, confirmation, running,
        );

        if let Some(current) = self
            .action_review
            .as_mut()
            .filter(|current| current.key == key)
        {
            current.review_copied = review_copied;
            current.remove_desktop_confirmed = remove_desktop_confirmed;
            if let Some(plan) = review_dependencies {
                current.intent = Intent::RemoveUnusedAptDependencies;
                current.plan = plan;
                current.review_copied = None;
                current.focus_requested = false;
                self.action_result = None;
                self.action_progress = None;
                self.unused_apt_packages.clear();
                ctx.request_repaint();
            }
            if review_xfce_sign_out {
                current.plan = super::setup::plan::with_xfce_sign_out(current.plan.clone());
                current.remove_desktop_confirmed = false;
                self.action_result = None;
                self.action_progress = None;
                ctx.request_repaint();
            }
            if review_reset {
                if let Some(plan) = reset_plan {
                    current.intent = reset_intent;
                    current.remove_desktop_confirmed = false;
                    current.plan = plan;
                    current.focus_requested = false;
                    ctx.request_repaint();
                }
            }
            if focus_once {
                current.focus_requested = true;
            }
        }
        if cancel_after_step {
            if let Some(cancel) = &self.action_cancel {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                self.action_status =
                    "Cancellation requested; the current step will finish first.".into();
            }
        }
        if cancel {
            self.action_password.clear();
            self.action_vnc_password.clear();
            self.action_vnc_password_confirm.clear();
            self.action_review = None;
            self.action_result = None;
            self.desktop_sign_in_error = None;
            self.action_history_warning = None;
            self.action_status.clear();
            self.action_progress = None;
            self.unused_apt_packages.clear();
            self.action_logs.clear();
        }
        if approve {
            self.spawn_approved_action(ui.ctx(), stop_rdp_only);
        }
    }
}
