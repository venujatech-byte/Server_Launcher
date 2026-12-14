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
            cancel = false;
            cancel_after_step = false;
        }
        if let Some(after_step) = confirmation {
            let title = if after_step { "Cancel after this step?" } else { "Close the action window?" };
            dialog_window(title, confirmation_id, palette, screen)
                .default_width(310.0)
                .min_width(240.0)
                .max_width(330.0)
                .frame(card_frame(palette, 1, 12.0))
                .show(&ctx, |ui| {
                    apply_dialog_style(ui, palette);
                    ui.strong(title);
                    ui.label(if after_step {
                        "The current command will finish. Any remaining steps will be skipped."
                    } else {
                        "This closes the review and discards the output shown in this window."
                    });
                    ui.horizontal_wrapped(|ui| {
                        if kit::secondary_button(ui, "Keep open", palette).clicked() {
                            confirmation = None;
                        }
                        let label = if after_step { "Confirm cancellation" } else { "Close window" };
                        if kit::destructive_button(ui, label, palette).clicked() {
                            confirmation = None;
                            cancel_after_step = after_step && running;
                            cancel = !running;
                        }
                    });
                });
        }
        ctx.data_mut(|data| match confirmation {
            Some(after_step) => data.insert_temp(confirmation_id, after_step),
            None => data.remove::<bool>(confirmation_id),
        });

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
            if let Some(action) = self.action_review.as_ref() {
                let mut host = action.host.clone();
                host.strict_host_key = true;
                let plan = reviewed_stop_scope(action.plan.clone(), stop_rdp_only);
                let protocol = action.protocol;
                let intent = action.intent;
                let distro = action.distro.clone();
                let os_id = action.os_id.clone();
                let os_version = action.os_version.clone();
                let prior_unit_active = action.prior_unit_active;
                let prior_unit_enabled = action.prior_unit_enabled;
                let password = if action.needs_password {
                    Some(std::mem::take(&mut self.action_password))
                } else {
                    None
                };
                let vnc_password = (intent == Intent::SetVncPassword)
                    .then(|| std::mem::take(&mut self.action_vnc_password));
                self.action_vnc_password_confirm.clear();
                let (sender, receiver) = std::sync::mpsc::channel();
                self.action_pending = Some(receiver);
                self.action_status.clear();
                self.action_progress = None;
                self.unused_apt_packages.clear();
                if intent == Intent::RemoveUnusedAptDependencies {
                    append_setup_output(&mut self.action_logs, "\nRemoving selected unused APT packages\n");
                } else if plan.steps.iter().any(|step| step.id == "sign-out-xfce") {
                    append_setup_output(&mut self.action_logs, "\nRetrying with reviewed XFCE sign-out\n");
                } else {
                    self.action_logs.clear();
                }
                self.action_result = None;
                self.desktop_sign_in_error = None;
                self.action_history_warning = None;
                let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                self.action_cancel = Some(cancel.clone());
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let mut completed_steps = Vec::new();
                    let mut completed_step_titles = Vec::new();
                    let verify_xrdp_start = protocol == DesktopProtocol::Rdp
                        && os_id.as_deref() != Some("windows")
                        && (matches!(intent, Intent::Start | Intent::Restart | Intent::RestrictXrdp)
                            || plan.steps.iter().any(|step| step.id == "restore-start"));
                    let verify_vnc_start = protocol == DesktopProtocol::Vnc
                        && matches!(intent, Intent::Start | Intent::Restart);
                    let verify_service_stop = intent == Intent::Stop;
                    let restore_exposure = intent == Intent::RestoreState
                        && plan.steps.iter().any(|step| matches!(step.id, "restore-start" | "restore-enable"));
                    let mut ownership_before = None;
                    let preflight = if verify_xrdp_start || verify_vnc_start || verify_service_stop || restore_exposure || intent.changes_packages() || matches!(intent, Intent::ConfigureSession | Intent::RemoveSession | Intent::SetVncPassword | Intent::DisableWindowsRdp | Intent::EnableBuilderRepository | Intent::GrantXrdpKeyAccess) {
                        super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                            .map_err(|error| format!("Could not refresh service state before running the approved plan: {error}"))
                            .and_then(|report| {
                                if report.os_id != os_id || report.os_version != os_version {
                                    return Err("The host OS release changed. Scan again and review a new plan.".into());
                                }
                                if matches!(intent, Intent::InstallAndStart | Intent::InstallDesktop | Intent::InstallAudio) {
                                    ownership_before = Some(report.clone());
                                }
                                if restore_exposure {
                                    if report.init_system == Some(super::setup::model::InitSystem::Systemd)
                                        && report.rdp.unit_present == Some(true)
                                        && report.rdp.configured_loopback == Some(true)
                                        && report.rdp.unit_active == prior_unit_active
                                        && report.rdp.unit_enabled == prior_unit_enabled
                                    {
                                        return Ok(());
                                    }
                                    return Err("XRDP service state or loopback configuration changed. Scan again and review the restore.".into());
                                }
                                if intent == Intent::RemoveUnusedAptDependencies {
                                    if report.package_manager.as_deref() == Some("apt")
                                        && report.package_scan_complete == Some(true)
                                    {
                                        return Ok(());
                                    }
                                    return Err("A complete APT package inventory is required before removing dependencies.".into());
                                }
                                let current_plan = setup_action_plan(&host, &report, protocol, intent)
                                    .map(|current| reviewed_stop_scope(current, stop_rdp_only))
                                    .and_then(|current| {
                                        if plan.steps.iter().any(|step| step.id == "sign-out-xfce") {
                                            if report.init_system != Some(super::setup::model::InitSystem::Systemd) {
                                                return Err("Automatic XFCE sign-out requires systemd-logind.".into());
                                            }
                                            Ok(super::setup::plan::with_xfce_sign_out(current))
                                        } else {
                                            Ok(current)
                                        }
                                    });
                                match current_plan {
                                    Ok(current) if current == plan => Ok(()),
                                    Ok(_) => Err("The service plan changed. Review it again after the scan.".into()),
                                    Err(reason) => Err(format!("Service action conditions changed: {reason}")),
                                }
                            })
                    } else {
                        Ok(())
                    };
                    let result = preflight.and_then(|()| {
                        super::setup::exec::run_approved_plan(
                            &host,
                            &plan,
                            password,
                            vnc_password,
                            &cancel,
                            |event| {
                                if let super::setup::exec::ActionEvent::StepFinished { index, .. } =
                                    &event
                                {
                                    if let Some(step) = plan.steps.get(index.saturating_sub(1)) {
                                        completed_steps.push(step.id.to_owned());
                                        completed_step_titles.push(step.title.to_owned());
                                    }
                                }
                                let _ = sender.send(event);
                                ctx.request_repaint();
                            },
                        )
                    });
                    let mut verified_loopback_port = None;
                    let result = result.and_then(|completed| {
                        if verify_service_stop {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify service stop: {error}"))?;
                            if let Some(reason) = service_stop_verification_failure(report.service(protocol)) {
                                return Err(format!("Stop could not be verified: {reason}."));
                            }
                            if plan.steps.iter().any(|step| step.id == "stop-sesman")
                                && report.xrdp_sesman_unit_active != Some(false)
                            {
                                return Err("Stop could not be verified: the XRDP session manager is not confirmed stopped.".into());
                            }
                        } else if matches!(intent, Intent::Uninstall | Intent::UninstallReset) {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify package removal: {error}"))?;
                            if let Some(reason) = removal_verification_failure(&report, protocol) {
                                return Err(format!("Removal could not be verified: {reason}"));
                            }
                            if plan.steps.iter().any(|step| step.id == "remove-session") {
                                if let Some(reason) = session_removal_verification_failure(&report, protocol) {
                                    return Err(format!("Server removal was verified, but session cleanup could not be confirmed: {reason}."));
                                }
                            }
                            let ownership_scope = if protocol == DesktopProtocol::Rdp { "rdp" } else { "vnc" };
                            let ownership_update = super::setup::ownership::forget_absent(&host, &report)
                                .and_then(|_| super::setup::ownership::forget_component(&host, &report, ownership_scope));
                            if let Err(error) = ownership_update {
                                let _ = sender.send(super::setup::exec::ActionEvent::HistoryWarning(
                                    format!("Package removal was verified, but local ownership records could not be updated: {error}."),
                                ));
                                ctx.request_repaint();
                            }
                        } else if intent == Intent::GrantXrdpKeyAccess {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify XRDP key access: {error}"))?;
                            if report.xrdp_ssl_cert_member != Some(true) {
                                return Err("The scan did not confirm XRDP membership in ssl-cert for the packaged key.".into());
                            }
                        } else if intent == Intent::InstallEpelRelease {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify EPEL installation: {error}"))?;
                            let requires_next = plan.steps.iter().any(|step| step.command.ends_with(" epel-next-release"));
                            let enabled = |repo| report.enabled_extra_repositories.as_deref()
                                .is_some_and(|repos| repos.split(", ").any(|id| id == repo));
                            let expected_repo = plan.steps.iter().find(|step| step.id == "enable-epel")
                                .and_then(|step| step.command.split_whitespace().last())
                                .unwrap_or("epel");
                            if report.epel_release_installed != Some(true) || !enabled(expected_repo)
                                || (requires_next && (report.epel_next_release_installed != Some(true) || !enabled("epel-next")))
                            {
                                return Err("The scan did not confirm the requested release packages and enabled repositories.".into());
                            }
                        } else if intent == Intent::EnableBuilderRepository {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify repository enablement: {error}"))?;
                            let expected = plan.steps.first().and_then(|step| step.command.split_whitespace().last());
                            if !expected.is_some_and(|repo| report.enabled_extra_repositories.as_deref()
                                .is_some_and(|repos| repos.split(", ").any(|id| id == repo)))
                            {
                                return Err("The scan did not confirm that the selected repository is enabled.".into());
                            }
                        } else if intent == Intent::DisableWindowsRdp {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify Windows RDP disable: {error}"))?;
                            if let Some(reason) = windows_rdp_disable_verification_failure(&report) {
                                return Err(reason.into());
                            }
                        } else if intent == Intent::RemoveAudio {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify xrdp audio removal: {error}"))?;
                            let expected = plan.steps.iter().find(|step| step.id == "uninstall")
                                .and_then(|step| step.command.split_whitespace().last());
                            if !expected.is_some_and(|package| report.xrdp_audio_removed.iter().any(|removed| removed == package)) {
                                return Err("The scan could not confirm removal of the selected audio package.".into());
                            }
                            let ownership_update = super::setup::ownership::forget_absent(&host, &report)
                                .and_then(|_| super::setup::ownership::forget_component(&host, &report, "audio"));
                            if let Err(error) = ownership_update {
                                let _ = sender.send(super::setup::exec::ActionEvent::HistoryWarning(
                                    format!("Audio package removal was verified, but local ownership records could not be updated: {error}."),
                                ));
                                ctx.request_repaint();
                            }
                        } else if matches!(intent, Intent::RemoveDesktop | Intent::RemoveDesktopData) {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify XFCE package removal: {error}"))?;
                            let expected = plan.steps.iter().find(|step| step.id == "uninstall")
                                .map(|step| step.command.split_ascii_whitespace().filter(|token| {
                                    super::setup::model::XFCE_REMOVAL_PACKAGES.contains(token)
                                }).collect::<Vec<_>>()).unwrap_or_default();
                            if report.package_scan_complete != Some(true)
                                || report.installed_packages.iter().any(|installed| expected.contains(&installed.name.as_str()))
                            {
                                return Err("The scan could not confirm removal of all selected XFCE packages.".into());
                            }
                            if report.has_xfce_session() {
                                return Err("The selected packages were removed, but an XFCE session entry remains. Review the remaining desktop components manually.".into());
                            }
                            match report.xfce_core_executables.as_deref() {
                                Some("") => {}
                                Some(remaining) => return Err(format!("The selected XFCE packages were removed, but core executables remain: {remaining}.")),
                                None => return Err("The scan could not verify whether core XFCE executables remain.".into()),
                            }
                            let _ = sender.send(super::setup::exec::ActionEvent::Output(
                                "\nVerified: the selected XFCE packages, X11 session entry and core executables are absent.\n".into(),
                            ));
                            if intent == Intent::RemoveDesktopData && report.xfce_settings_present != Some(false) {
                                if expected.is_empty() {
                                    return Err("The scan could not confirm deletion of the SSH user’s XFCE settings.".into());
                                }
                                let _ = sender.send(super::setup::exec::ActionEvent::HistoryWarning(
                                    "XFCE was uninstalled. Optional settings cleanup could not be confirmed. Review the output or retry Delete XFCE settings.".into(),
                                ));
                            }
                            let ownership_update = super::setup::ownership::forget_absent(&host, &report)
                                .and_then(|_| super::setup::ownership::forget_component(&host, &report, "desktop"));
                            if let Err(error) = ownership_update {
                                let _ = sender.send(super::setup::exec::ActionEvent::HistoryWarning(
                                    format!("XFCE package removal was verified, but local ownership records could not be updated: {error}."),
                                ));
                                ctx.request_repaint();
                            }
                        } else if intent == Intent::InstallVncClipboard {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify xclip installation: {error}"))?;
                            if !report.installed_packages.iter().any(|package| package.name == "xclip") {
                                return Err("The scan could not confirm that xclip was installed.".into());
                            }
                        } else if intent == Intent::InstallAudio {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify xrdp audio installation: {error}"))?;
                            let expected = plan.steps.iter().find(|step| step.id == "install")
                                .and_then(|step| step.command.split_whitespace().last());
                            if expected.is_none() || report.xrdp_audio_package.as_deref() != expected
                                || report.xrdp_audio_files_present != Some(true)
                            {
                                return Err("The scan could not confirm the selected audio package, playback module, and startup entry.".into());
                            }
                        } else if intent == Intent::InstallDesktop {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify XFCE installation: {error}"))?;
                            if !report.has_xfce_session() {
                                return Err("The package command finished, but the scan did not find an XFCE X11 session entry.".into());
                            }
                        } else if intent == Intent::RemoveSession {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify session-file removal: {error}"))?;
                            if let Some(reason) =
                                session_removal_verification_failure(&report, protocol)
                            {
                                return Err(format!(
                                    "Session-file removal could not be verified: {reason}"
                                ));
                            }
                        } else if intent == Intent::ConfigureSession {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify the desktop startup file: {error}"))?;
                            let present = match protocol {
                                DesktopProtocol::Rdp => report.rdp_session_file,
                                DesktopProtocol::Vnc => Some(plan.steps.iter().any(|step| match step.command.as_ref() {
                                    "setup-vnc-xstartup xdg" => report.vnc_xstartup_xdg,
                                    "setup-vnc-xstartup legacy" => report.vnc_xstartup_legacy,
                                    "setup-vnc-xstartup fedora"
                                    | "setup-vnc-xstartup rpm-legacy"
                                    | "setup-vnc-xstartup rpm-xdg" => report.vnc_managed_session_config,
                                    _ => false,
                                })),
                            };
                            if present != Some(true) {
                                return Err("The scan could not confirm the desktop startup file.".into());
                            }
                            if plan.steps.iter().any(|step| step.id == "vnc-display-one-mapping")
                                && report.vnc_display_one_mapping != Some(super::setup::model::VncDisplayMapping::SshUser)
                            {
                                return Err("The scan could not confirm TigerVNC display :1 is mapped to the SSH user.".into());
                            }
                        } else if intent == Intent::SetVncPassword {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify the TigerVNC password file: {error}"))?;
                            if report.vnc_password_file_status != Some(super::setup::model::VncPasswordFileStatus::Ready) {
                                return Err("The scan could not confirm a safe TigerVNC password file for this user.".into());
                            }
                        } else if intent == Intent::InstallAndStart || verify_xrdp_start || verify_vnc_start {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify the server after the action: {error}"))?;
                            if report.service(protocol).installed != Some(true) {
                                return Err("The action completed, but the scan could not confirm the server is installed.".into());
                            }
                            if verify_vnc_start
                                && report.vnc_display_one_unit_active != Some(true)
                            {
                                return Err("TigerVNC start or restart finished, but the display :1 unit is not confirmed active.".into());
                            }
                            if verify_vnc_start
                                && (report.vnc_display_one_mapping != Some(super::setup::model::VncDisplayMapping::SshUser)
                                    || report.vnc_localhost_config != Some(super::setup::model::VncLocalhostConfig::Confirmed))
                            {
                                return Err("The fresh scan no longer confirms the :1 mapping and localhost configuration.".into());
                            }
                            if intent == Intent::InstallAndStart && protocol == DesktopProtocol::Rdp
                                && super::setup::manual::rpm_rdp_packages(&report).is_some()
                                && !report.rpm_rdp_companions
                            {
                                return Err("The scan could not confirm the Xorg backend and XRDP SELinux policy packages.".into());
                            }
                            if plan.steps.iter().any(|step| step.id == "sesman")
                                && report.xrdp_sesman_unit_active != Some(true)
                            {
                                return Err("The scan could not confirm that xrdp-sesman is running.".into());
                            }
                            let existing_network_listener = matches!(intent, Intent::Start | Intent::Restart)
                                && plan.warnings.iter().any(|warning| warning == super::setup::plan::XRDP_NETWORK_START_WARNING)
                                && report.rdp.listener_scan_complete
                                && report.rdp.unit_active == Some(true)
                                && report.rdp.listeners.iter().any(|listener| listener.port == 3389);
                            if protocol == DesktopProtocol::Rdp
                                && (!report.rdp.listener_scan_complete
                                    || ((verify_xrdp_start || plan.steps.iter().any(|step| step.id == "start")
                                        || report.rdp.unit_active == Some(true)
                                        || !report.rdp.listeners.is_empty())
                                        && !report.rdp.has_configured_loopback_listener()
                                        && !existing_network_listener))
                            {
                                return Err("The XRDP action ran, but the scan could not verify its listener state. Review the service and its bind address before connecting.".into());
                            }
                            if verify_vnc_start && setup_vnc_display_one_loopback_port(&report.vnc).is_none() {
                                return Err("TigerVNC is not confirmed listening on a localhost-only VNC port. Review its service and binding before connecting.".into());
                            }
                            let loopback_port = match protocol {
                                DesktopProtocol::Rdp if report.rdp.has_configured_loopback_listener() => report.rdp.configured_port,
                                DesktopProtocol::Vnc if verify_vnc_start => setup_vnc_display_one_loopback_port(&report.vnc),
                                _ => None,
                            };
                            if let Some(port) = loopback_port {
                                let request = setup_tunnel_probe(&host, protocol, port);
                                let message = run_with_target(&request, None, Duration::from_secs(5))
                                    .map_err(|error| format!("{} is listening locally, but its SSH tunnel handshake failed: {error}", protocol.label()))?;
                                verified_loopback_port = Some(request.port);
                                let _ = sender.send(super::setup::exec::ActionEvent::Output(message));
                                ctx.request_repaint();
                            }
                        }
                        Ok(completed)
                    });
                    if matches!(intent, Intent::InstallAndStart | Intent::InstallDesktop | Intent::InstallAudio)
                        && completed_steps.iter().any(|step| step == "install")
                    {
                        let mut requested = plan.steps.iter()
                            .filter(|step| step.id == "install")
                            .flat_map(|step| super::setup::ownership::requested_packages(&step.command))
                            .collect::<Vec<_>>();
                        if intent == Intent::InstallDesktop {
                            requested.extend(super::setup::model::XFCE_REMOVAL_PACKAGES.iter().copied().map(str::to_owned));
                        }
                        let component = match intent {
                            Intent::InstallAndStart if protocol == DesktopProtocol::Rdp => "rdp",
                            Intent::InstallAndStart => "vnc",
                            Intent::InstallDesktop => "desktop",
                            Intent::InstallAudio => "audio",
                            _ => "unknown",
                        };
                        let ownership_result = ownership_before.as_ref()
                            .ok_or_else(|| "The pre-install package scan was unavailable.".to_string())
                            .and_then(|before| super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify package ownership after install: {error}"))
                                .and_then(|after| super::setup::ownership::record_install(&host, before, &after, &requested, component)));
                        match ownership_result {
                            Ok(0) => {
                                let _ = sender.send(super::setup::exec::ActionEvent::HistoryWarning(
                                    "Install completed, but no newly installed component packages were found in the inventory. Server Launcher did not record package ownership, so automatic uninstall may be unavailable; review the distro's package transaction before removing anything.".into(),
                                ));
                            },
                            Ok(count) => {
                                let _ = sender.send(super::setup::exec::ActionEvent::Output(
                                    format!("Recorded ownership for {count} newly installed remote desktop package(s).")));
                            },
                            Err(error) => {
                                let _ = sender.send(super::setup::exec::ActionEvent::HistoryWarning(
                                    format!("Install completed, but package ownership was not recorded: {error}. Review packages manually before uninstalling.")));
                            }
                        }
                        ctx.request_repaint();
                    }
                    if !completed_steps.is_empty() {
                        let action_completed =
                            result.is_ok()
                                || (!verify_xrdp_start && !verify_vnc_start && !verify_service_stop && !matches!(intent, Intent::InstallAndStart | Intent::Uninstall | Intent::UninstallReset | Intent::ConfigureSession | Intent::RemoveSession | Intent::SetVncPassword | Intent::InstallDesktop | Intent::RemoveDesktop | Intent::RemoveDesktopData | Intent::InstallVncClipboard | Intent::InstallAudio | Intent::RemoveAudio | Intent::DisableWindowsRdp | Intent::EnableBuilderRepository | Intent::InstallEpelRelease | Intent::GrantXrdpKeyAccess)
                                    && completed_steps.len() == plan.steps.len());
                        if let Err(warning) = super::setup::history::record_action(
                            &host,
                            protocol.label(),
                            plan.summary,
                            distro.as_deref(),
                            prior_unit_active,
                            prior_unit_enabled,
                            completed_steps,
                            action_completed,
                            match (result.is_ok(), intent) {
                                (true, Intent::InstallAndStart) => Some(true),
                                (true, Intent::Uninstall | Intent::UninstallReset) => Some(false),
                                _ => None,
                            },
                        ) {
                            let _ = sender
                                .send(super::setup::exec::ActionEvent::HistoryWarning(warning));
                        }
                    }
                    if result.is_ok() && matches!(intent, Intent::Uninstall | Intent::UninstallReset)
                        && plan.steps.iter().any(|step| {
                            step.id == "uninstall" && step.command.split_ascii_whitespace().any(|word| word == "apt-get")
                        })
                    {
                        let _ = sender.send(super::setup::exec::ActionEvent::Output(
                            "\nChecking for unused APT packages…\n".into(),
                        ));
                        ctx.request_repaint();
                        let event = match super::setup::exec::unused_apt_packages(&host) {
                            Ok(packages) => super::setup::exec::ActionEvent::UnusedAptPackages(packages),
                            Err(error) => super::setup::exec::ActionEvent::Output(format!("{error}\n")),
                        };
                        let _ = sender.send(event);
                    }
                    let _ = sender.send(super::setup::exec::ActionEvent::Finished {
                        result,
                        completed_step_titles,
                        total_steps: plan.steps.len(),
                        verified_loopback_port,
                    });
                    ctx.request_repaint();
                });
            }
        }
    }
}
