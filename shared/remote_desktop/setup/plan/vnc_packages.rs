fn install_apt_vnc(
    report: &ServiceInventoryReport,
    apt_install: String,
) -> Result<ActionPlan, &'static str> {
    if report.package_manager.as_deref() != Some("apt") {
        return Err("Automated TigerVNC installation requires a detected APT package manager.");
    }
    Ok(ActionPlan {
        summary: "Install TigerVNC",
        steps: vec![
            ActionStep {
                id: "package-index",
                title: "Update package index",
                command: Cow::Borrowed("sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 update"),
                effect: "Refreshes package metadata; uses noninteractive mode and waits up to 60 seconds for APT locks.",
                needs_root: true,
                undo_note: "No automatic undo is needed.",
            },
            ActionStep {
                id: "install",
                title: "Install TigerVNC",
                command: Cow::Owned(apt_install),
                effect: "Installs TigerVNC, SSH audio tools, and xclip for clipboard image sharing. Set the VNC password and start the session separately.",
                needs_root: true,
                undo_note: "Package removal is not part of automatic undo.",
            },
        ],
        warnings: vec![
            "After installation, rescan and configure the TigerVNC session. Use Set password to create this user's credential before starting the service.".into(),
        ],
    })
}

fn uninstall_apt_vnc(report: &ServiceInventoryReport) -> Result<ActionPlan, &'static str> {
    if report.package_manager.as_deref() != Some("apt") {
        return Err("Automated TigerVNC uninstall requires a detected APT package manager.");
    }
    if report.vnc.installed != Some(true) {
        return Err("TigerVNC installation is not confirmed. Scan again or use the manual steps.");
    }
    let disable_managed_display = report.vnc_only_enabled_apt_display_one
        && report.vnc.unit_enabled == Some(true)
        && matches!(report.os_id.as_deref(), Some("debian" | "ubuntu"))
        && report.vnc_display_one_mapping == Some(super::model::VncDisplayMapping::SshUser)
        && report.vnc_display_one_unit_present == Some(true)
        && report.vnc_display_one_unit_active == Some(false);
    if !report.vnc.listener_scan_complete
        || report.vnc.manual_process != Some(false)
        || !report.vnc.displays.is_empty()
        || !report.vnc.listeners.is_empty()
        || !(report.vnc.unit_present == Some(false)
            || (report.vnc.unit_active == Some(false)
                && (report.vnc.unit_enabled == Some(false) || disable_managed_display)))
    {
        return Err("Stop TigerVNC sessions and disable any unmanaged TigerVNC units before removing the package. Then scan again.");
    }
    let mut steps = Vec::new();
    if disable_managed_display {
        steps.push(ActionStep {
            id: "disable-vnc",
            title: "Disable the mapped TigerVNC display :1 service",
            command: Cow::Borrowed("sudo systemctl disable tigervncserver@:1.service"),
            effect: "Disables the confirmed SSH user's display :1 at boot.",
            needs_root: true,
            undo_note: "Re-enable the display manually if needed.",
        });
    }
    let warnings = uninstall_warnings(report, DesktopProtocol::Vnc);
    steps.push(ActionStep {
        id: "uninstall",
        title: "Uninstall TigerVNC",
        command: Cow::Borrowed("sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 -o APT::Get::AutomaticRemove=false remove -y tigervnc-standalone-server"),
        effect: "Removes the TigerVNC standalone server package and preserves its configuration.",
        needs_root: true,
        undo_note: "Reinstall with apt-get install tigervnc-standalone-server.",
    });
    Ok(ActionPlan {
        summary: "Uninstall TigerVNC",
        steps,
        warnings,
    })
}

fn vnc_uninstall_stop_steps(report: &ServiceInventoryReport) -> Option<Vec<ActionStep>> {
    use super::model::VncDisplayMapping;

    let service = &report.vnc;
    if !service.listener_scan_complete || service.installed != Some(true)
        || (service.manual_process != Some(true) && service.unit_active != Some(true))
    {
        return None;
    }
    let owner = report.user.as_deref()?;
    if service.displays.is_empty()
        || service.displays.iter().any(|display| display.user.as_deref() != Some(owner))
        || service.listeners.iter().any(|listener| {
            !service.displays.iter().any(|display| display.port == listener.port)
                || listener.owner.as_deref().is_some_and(|user| user != owner)
                || listener.process.as_deref().is_some_and(|name| !matches!(name, "Xtigervnc" | "Xvnc"))
        })
    {
        return None;
    }
    let apt = report.package_manager.as_deref() == Some("apt");
    if service.unit_active == Some(true) {
        if report.init_system != Some(InitSystem::Systemd)
            || report.vnc_display_one_unit_active != Some(true)
            || report.vnc_display_one_template_available != Some(true)
            || report.vnc_display_one_mapping != Some(VncDisplayMapping::SshUser)
            || service.displays.len() != 1
            || service.displays[0].display != ":1"
        {
            return None;
        }
        let unit = if matches!(report.os_id.as_deref(), Some("debian" | "ubuntu")) {
            "tigervncserver@:1.service"
        } else {
            "vncserver@:1.service"
        };
        let action = if service.unit_enabled == Some(true) {
            "disable --now"
        } else if service.unit_enabled == Some(false) {
            "stop"
        } else {
            return None;
        };
        return Some(vec![ActionStep {
            id: "stop-vnc-for-uninstall",
            title: "Stop the mapped TigerVNC service",
            command: format!("sudo systemctl {action} {unit}").into(),
            effect: "Disconnects the SSH user's mapped display :1 before removal. The app rescans before removing packages.",
            needs_root: true,
            undo_note: "Use the service manager to set up and restart the display if needed.",
        }]);
    }
    if service.manual_process != Some(true)
        || !matches!(report.uid, Some(uid) if uid >= 1000)
        || !(service.unit_present == Some(false)
            || (service.unit_active == Some(false) && service.unit_enabled == Some(false)))
    {
        return None;
    }
    let wrapper = if apt { "tigervncserver" } else { "vncserver" };
    let mut displays = std::collections::BTreeSet::new();
    for display in &service.displays {
        let number = display.display.strip_prefix(':')?.parse::<u16>().ok()?;
        if number > 59535 {
            return None;
        }
        displays.insert(number);
    }
    Some(displays.into_iter().map(|display| ActionStep {
        id: "stop-vnc-for-uninstall",
        title: "Stop the SSH user's TigerVNC session",
        command: format!("stop-vnc-for-uninstall {wrapper} {display}").into(),
        effect: "Disconnects this VNC display as its owner. The app rescans before removing packages.",
        needs_root: false,
        undo_note: "Start a new session if needed.",
    }).collect())
}
