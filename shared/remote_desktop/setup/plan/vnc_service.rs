pub(in crate::remote_desktop) fn vnc_session_config_mode(
    report: &ServiceInventoryReport,
) -> Option<&'static str> {
    if super::registry::resolve(report) != super::registry::Release::Listed {
        return None;
    }
    if report.os_id.as_deref() == Some("alpine")
        && report.package_manager.as_deref() == Some("apk")
        && report.init_system == Some(InitSystem::OpenRc)
    {
        let mut version = report.vnc.version.as_deref()?.split(|character: char| {
            !character.is_ascii_digit()
        });
        let major = version.find(|part| !part.is_empty())?.parse::<u32>().ok()?;
        let minor = version.find(|part| !part.is_empty())?.parse::<u32>().ok()?;
        return (major > 1 || (major == 1 && minor >= 16)).then_some("rpm-xdg");
    }
    if report.init_system != Some(InitSystem::Systemd) {
        return None;
    }
    if report.os_id.as_deref() == Some("fedora")
        && report.package_manager.as_deref() == Some("dnf")
    {
        return Some("fedora");
    }
    if report.os_id.as_deref() == Some("arch")
        && report.package_manager.as_deref() == Some("pacman")
    {
        let mut version = report.vnc.version.as_deref()?.split(|character: char| {
            !character.is_ascii_digit()
        });
        let major = version.find(|part| !part.is_empty())?.parse::<u32>().ok()?;
        let minor = version.find(|part| !part.is_empty())?.parse::<u32>().ok()?;
        return (major > 1 || (major == 1 && minor >= 14)).then_some("rpm-xdg");
    }
    if !matches!(
        report.os_id.as_deref(),
        Some("almalinux" | "rocky" | "centos" | "ol")
    ) || !matches!(report.package_manager.as_deref(), Some("dnf" | "yum"))
    {
        return None;
    }
    let mut version = report.vnc.version.as_deref()?.split(|character: char| {
        !character.is_ascii_digit()
    });
    let major = version.find(|part| !part.is_empty())?.parse::<u32>().ok()?;
    let minor = version.find(|part| !part.is_empty())?.parse::<u32>().ok()?;
    Some(if major > 1 || (major == 1 && minor >= 14) {
        "rpm-xdg"
    } else {
        "rpm-legacy"
    })
}

fn systemd_vnc_lifecycle_plan(
    report: &ServiceInventoryReport,
    intent: Intent,
) -> Result<ActionPlan, &'static str> {
    let debian_ubuntu = matches!(report.os_id.as_deref(), Some("debian" | "ubuntu"))
        && super::registry::resolve(report) == super::registry::Release::Listed
        && report.package_manager.as_deref() == Some("apt");
    let rpm_mode = vnc_session_config_mode(report);
    if !(debian_ubuntu || rpm_mode.is_some())
        || report.init_system != Some(InitSystem::Systemd)
        || report.vnc.installed != Some(true)
        || report.vnc_display_one_template_available != Some(true)
        || report.vnc_display_one_unit_present != Some(true)
        || !report.vnc.listener_scan_complete
        || report.vnc_display_one_mapping != Some(super::model::VncDisplayMapping::SshUser)
        || !matches!(report.uid, Some(uid) if uid >= 1000)
    {
        return Err("TigerVNC lifecycle requires a listed supported Linux host and a confirmed display :1 unit mapped to the regular SSH user. Scan again or use the manual steps.");
    }

    if intent == Intent::Stop && report.vnc_display_one_unit_active == Some(true) {
        return Ok(vnc_display_one_plan(
            if rpm_mode.is_some() {
                "vncserver@:1.service"
            } else {
                "tigervncserver@:1.service"
            },
            "stop",
            "Stop TigerVNC display :1",
            "Stops only the mapped SSH user's TigerVNC display :1.",
        ));
    }

    let vnc_startup_ready = if rpm_mode.is_some() {
        report.vnc_managed_session_config
    } else {
        match (report.os_id.as_deref(), report.os_version.as_deref()) {
            (Some("debian"), Some("12")) | (Some("ubuntu"), Some("22.04" | "24.04")) => {
                report.vnc_xstartup_legacy
            }
            (Some("debian"), Some("13")) | (Some("ubuntu"), Some("26.04")) => {
                report.vnc_xstartup_xdg
            }
            _ => false,
        }
    };
    if report.vnc.manual_process != Some(false)
        || report.vnc_password_file_status != Some(super::model::VncPasswordFileStatus::Ready)
        || report.vnc_localhost_config != Some(super::model::VncLocalhostConfig::Confirmed)
        || !vnc_startup_ready
        || !report.has_xfce_session()
    {
        return Err("Starting TigerVNC requires a confirmed password file, XFCE startup, localhost configuration, and no unmanaged VNC process. Scan again or use the manual steps.");
    }

    let (verb, title, effect) = match intent {
        Intent::Start
            if report.vnc_display_one_unit_active == Some(false)
                && report.vnc.displays.is_empty()
                && !report
                    .vnc
                    .listeners
                    .iter()
                    .any(|listener| listener.port == 5901) =>
        {
            (
                "start",
                "Start TigerVNC display :1",
                "Starts the mapped SSH user's TigerVNC display :1, which the scan confirmed is configured for localhost only.",
            )
        }
        Intent::Restart
            if report.vnc_display_one_unit_active == Some(true)
                && report.vnc_localhost_config == Some(super::model::VncLocalhostConfig::Confirmed)
                && report.vnc.exposure() == super::model::Exposure::LocalhostOnly =>
        {
            (
                "restart",
                "Restart TigerVNC display :1",
                "Restarts only the mapped SSH user's TigerVNC display :1.",
            )
        }
        Intent::Start => {
            return Err("TigerVNC display :1 is already running, its port is occupied, or its status is unknown. Scan again before starting it.");
        }
        Intent::Stop | Intent::Restart => {
            return Err("TigerVNC display :1 is not confirmed running on localhost. Scan again before this action.");
        }
        _ => return Err("Unsupported TigerVNC lifecycle action."),
    };

    Ok(vnc_display_one_plan(
        if rpm_mode.is_some() {
            "vncserver@:1.service"
        } else {
            "tigervncserver@:1.service"
        },
        verb,
        title,
        effect,
    ))
}

fn vnc_display_one_plan(
    unit: &'static str,
    verb: &'static str,
    title: &'static str,
    effect: &'static str,
) -> ActionPlan {
    ActionPlan {
        summary: title,
        steps: vec![ActionStep {
            id: "vnc-display-one-service",
            title,
            command: Cow::Owned(format!("sudo systemctl {verb} {unit}")),
            effect,
            needs_root: true,
            undo_note: "Use the service manager to restore the previous display state. Restarting or stopping disconnects the active VNC session.",
        }],
        warnings: vec![
            "Experimental. This controls only display :1 and relies on the installed distribution TigerVNC unit. Stopping or restarting disconnects its VNC session; verify access through the SSH tunnel after starting.".into(),
        ],
    }
}
