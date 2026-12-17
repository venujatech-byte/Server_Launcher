impl ServerDetection {
    fn spawn_approved_action(&mut self, ctx: &egui::Context, stop_rdp_only: bool) {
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
            let ctx = ctx.clone();
            launcher_core::runtime_work::spawn(move || {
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
