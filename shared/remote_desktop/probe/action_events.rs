impl ServerDetection {
    fn poll_service_events(&mut self, ctx: &egui::Context, timeout: Duration) {
        let events = self
            .action_pending
            .as_ref()
            .map(|receiver| receiver.try_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for event in events {
            match event {
                super::setup::exec::ActionEvent::StepStarted {
                    index,
                    total,
                    title,
                } => {
                    self.action_status = title.to_owned();
                    self.action_progress = Some((index.saturating_sub(1), total));
                    let time = chrono::Local::now().format("%H:%M:%S");
                    append_setup_output(&mut self.action_logs, &format!("[{time}] Step {index}/{total}: {title}"));
                }
                super::setup::exec::ActionEvent::StepFinished {
                    index,
                    total,
                    title,
                    output,
                } => {
                    self.action_progress = Some((index, total));
                    self.action_status = if index == total {
                        String::new()
                    } else {
                        format!("Completed: {title}")
                    };
                    if !output.trim().is_empty() {
                        append_setup_output(&mut self.action_logs, &output);
                    }
                }
                super::setup::exec::ActionEvent::Output(output) => {
                    append_setup_output(&mut self.action_logs, &output);
                }
                super::setup::exec::ActionEvent::UnusedAptPackages(packages) => {
                    self.unused_apt_packages = packages.into_iter().map(|package| (package, false)).collect();
                }
                super::setup::exec::ActionEvent::HistoryWarning(warning) => {
                    self.action_history_warning = Some(warning);
                }
                super::setup::exec::ActionEvent::Finished {
                    result,
                    completed_step_titles,
                    total_steps,
                    verified_loopback_port,
                } => {
                    self.action_pending = None;
                    self.action_cancel = None;
                    self.history_cache = None;
                    let rejected = matches!(&result, Err(error) if error.starts_with("Sudo password was rejected."));
                    let retry = if rejected {
                        self.action_review.as_mut().is_some_and(|action| {
                            action.password_attempts += 1;
                            action.password_attempts < 3
                        })
                    } else {
                        false
                    };
                    if retry {
                        if let Some(action) = &self.action_review {
                            self.action_status = format!(
                                "Sudo password was rejected ({}/3). Enter it again.",
                                action.password_attempts
                            );
                        }
                    } else if let Some(action) = self.action_review.as_ref() {
                        let result = if rejected {
                            Err("Three sudo password attempts failed. Use the manual instructions or verify the account's sudo access.".into())
                        } else {
                            with_partial_progress(result, &completed_step_titles, total_steps)
                        };
                        if result.is_ok()
                            && matches!(
                                action.intent,
                                super::setup::plan::Intent::Start
                                    | super::setup::plan::Intent::Restart
                                    | super::setup::plan::Intent::RestrictXrdp
                                    | super::setup::plan::Intent::InstallAndStart
                            )
                        {
                            if action.intent != super::setup::plan::Intent::InstallAndStart
                                || verified_loopback_port.is_some()
                            {
                                self.action_port_update = Some((
                                    action.host.id.clone(),
                                    action.key.clone(),
                                    action.protocol,
                                    Instant::now(),
                                    verified_loopback_port,
                                ));
                            }
                        }
                        if result.is_ok() && action.protocol == DesktopProtocol::Rdp
                            && action.intent == Intent::Start
                            && action.os_id.as_deref() != Some("windows")
                        {
                            // A successful non-loopback start is restricted to Ubuntu's default port.
                            self.started_xrdp = Some((
                                action.key.clone(),
                                verified_loopback_port.unwrap_or(3389),
                                verified_loopback_port.is_some(),
                            ));
                        }
                        // For destructive actions (Uninstall) or successful installs, clear the
                        // stale cached result immediately so the UI shows the scan placeholder
                        // instead of the old state while the post-action rescan runs.
                        if matches!(
                            action.intent,
                            super::setup::plan::Intent::Uninstall
                                | super::setup::plan::Intent::InstallAndStart
                        ) {
                            self.last = None;
                        }
                        if result.is_ok()
                            && action.protocol == DesktopProtocol::Vnc
                            && action.intent == Intent::InstallAndStart
                        {
                            self.active_tab = ServiceTab::Setup;
                        }
                        match &result {
                            Ok(_) => append_setup_output(&mut self.action_logs, "Done"),
                            Err(error) => append_setup_output(&mut self.action_logs, error),
                        }
                        self.action_result = Some(result);
                        self.start(action.host.clone(), action.key.clone(), timeout, ctx.clone());
                    }
                    self.action_password.clear();
                    self.action_vnc_password.clear();
                    self.action_vnc_password_confirm.clear();
                }
            }
        }
        if let Some((_, receiver)) = &self.pending {
            use std::sync::mpsc::TryRecvError;
            match receiver.try_recv() {
                Ok(result) => {
                    self.last = self
                        .pending
                        .take()
                        .map(|(key, _)| (key, result, Instant::now()));
                }
                Err(TryRecvError::Disconnected) => {
                    self.last = self.pending.take().map(|(key, _)| {
                        (
                            key,
                            Err("The server scan stopped unexpectedly.".into()),
                            Instant::now(),
                        )
                    });
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }
}
