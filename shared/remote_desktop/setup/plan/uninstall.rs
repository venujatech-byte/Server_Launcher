fn reset_uninstall_plan(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
) -> Result<ActionPlan, &'static str> {
    if report.os_id.as_deref() == Some("windows") {
        return Err("Use the Windows or vendor instructions for configuration cleanup.");
    }
    let mut plan = build_plan(report, protocol, Intent::Uninstall)?;
    plan.summary = match protocol {
        DesktopProtocol::Rdp => "Uninstall & Delete Data XRDP",
        DesktopProtocol::Vnc => "Uninstall & Delete Data TigerVNC",
    };
    let apt = report.package_manager.as_deref() == Some("apt");
    if apt {
        let step = plan.steps.iter_mut().find(|step| step.id == "uninstall")
            .ok_or("The uninstall plan does not contain a package removal.")?;
        step.command = step.command.replacen(" remove -y ", " purge -y ", 1).into();
        step.title = "Purge the server package";
        step.effect = "Removes the selected server package and its package-managed configuration.";
        plan.warnings.push("APT purge permanently removes the selected package’s configuration. Back up settings you want to keep.".into());
    }
    if apt && protocol == DesktopProtocol::Rdp {
        plan.steps.push(ActionStep {
            id: "reset-xrdp",
            title: "Remove the verified XRDP startup guard",
            command: Cow::Borrowed("sudo setup-reset-xrdp"),
            effect: "Verifies the package purge and removes the unchanged Server Launcher startup guard, if present.",
            needs_root: true,
            undo_note: "Custom overrides and backups are preserved.",
        });
    }
    if let Ok(session) = build_plan(report, protocol, Intent::RemoveSession) {
        plan.steps.extend(session.steps);
    }
    if protocol == DesktopProtocol::Vnc
        && report.vnc_password_file_status == Some(super::model::VncPasswordFileStatus::Ready)
        && matches!(report.uid, Some(uid) if uid >= 1000)
    {
        let mode = match (report.os_id.as_deref(), report.os_version.as_deref(), vnc_session_config_mode(report)) {
            (_, _, Some("rpm-legacy")) | (Some("debian"), Some("12"), _) |
                (Some("ubuntu"), Some("22.04" | "24.04"), _) => Some("legacy"),
            (_, _, Some(_)) | (Some("debian"), Some("13"), _) |
                (Some("ubuntu"), Some("26.04"), _) => Some("xdg"),
            _ => None,
        };
        if let Some(mode) = mode {
            plan.steps.push(ActionStep {
                id: "remove-vnc-password",
                title: "Delete the SSH user’s TigerVNC password file",
                command: format!("remove-vnc-password {mode}").into(),
                effect: "Deletes the inspected owner-only TigerVNC password file for this SSH user.",
                needs_root: false,
                undo_note: "A new TigerVNC password must be set before reconnecting.",
            });
        }
    }
    if !apt && plan.steps.last().is_none_or(|step| step.id == "uninstall") {
        plan.warnings.push("The scan found no verified residual files. Only the selected package will be removed.".into());
    }
    Ok(plan)
}

fn uninstall_warnings(report: &ServiceInventoryReport, protocol: DesktopProtocol) -> Vec<String> {
    let service = report.service(protocol);
    let mut warnings = vec!["Uninstalling may disconnect remote sessions. Review the reported displays, process IDs, and owners before continuing.".into()];
    if !service.listeners.is_empty() || !service.displays.is_empty() {
        warnings.push("The following sessions or listeners may be disconnected:".into());
        for display in &service.displays {
            warnings.push(format!(
                "Display {} on port {} (owner: {}).",
                display.display,
                display.port,
                display.user.as_deref().unwrap_or("unknown")
            ));
        }
        for listener in &service.listeners {
            warnings.push(format!(
                "{} on {}:{} (PID: {}, owner: {}).",
                listener.process.as_deref().unwrap_or("Unknown process"),
                listener.address,
                listener.port,
                listener.pid.map_or_else(|| "unknown".into(), |pid| pid.to_string()),
                listener.owner.as_deref().unwrap_or("unknown")
            ));
        }
    }
    warnings
}
