fn remove_session(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
) -> Result<ActionPlan, &'static str> {
    if !matches!(report.uid, Some(uid) if uid >= 1000) {
        return Err("Session-file removal requires the regular SSH user's account.");
    }
    let (summary, title, command) = match protocol {
        DesktopProtocol::Rdp => match report.rdp_session_owned.as_deref() {
            Some(mode @ ("debian" | "el" | "suse" | "alpine-xsession" | "alpine-xinitrc")) => {
                let command_mode = if mode.starts_with("alpine-") { "alpine" } else { mode };
                ("Remove owned XRDP session file", "Remove unchanged XRDP session file", format!("remove-rdp-xsession {command_mode}"))
            }
            _ => return Err("No unchanged Server Launcher-owned XRDP session file is recorded."),
        },
        DesktopProtocol::Vnc => match report.vnc_session_owned.as_deref() {
            Some(mode @ ("legacy" | "xdg" | "fedora" | "rpm-legacy" | "rpm-xdg")) => {
                ("Remove owned TigerVNC session files", "Remove unchanged TigerVNC session files", format!("remove-vnc-xstartup {mode}"))
            }
            _ => return Err("No unchanged Server Launcher-owned TigerVNC session files are recorded."),
        },
    };
    Ok(ActionPlan {
        summary,
        steps: vec![ActionStep {
            id: "remove-session",
            title,
            command: Cow::Owned(command),
            effect: "Removes only session files with a matching Server Launcher ownership marker and exact generated contents. User-edited files are preserved.",
            needs_root: false,
            undo_note: "Review the installation instructions to recreate the session files if needed.",
        }],
        warnings: vec!["The removal script checks every recorded file before deleting any of them. A changed or missing file stops removal without deleting the others.".into()],
    })
}

fn configure_session(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
    apt_systemd: bool,
) -> Result<ActionPlan, &'static str> {
    if protocol == DesktopProtocol::Vnc {
        let rpm_mode = vnc_session_config_mode(report);
        let (command, title) = match (report.os_id.as_deref(), report.os_version.as_deref()) {
            (Some("fedora"), _) if rpm_mode == Some("fedora") => ("setup-vnc-xstartup fedora", "Create ~/.config/tigervnc/config"),
            (_, _) if rpm_mode == Some("rpm-legacy") => ("setup-vnc-xstartup rpm-legacy", "Create ~/.vnc/config"),
            (_, _) if rpm_mode == Some("rpm-xdg") => ("setup-vnc-xstartup rpm-xdg", "Create ~/.config/tigervnc/config"),
            (Some("debian"), Some("12")) | (Some("ubuntu"), Some("22.04" | "24.04")) => ("setup-vnc-xstartup legacy", "Create ~/.vnc/xstartup"),
            (Some("debian"), Some("13")) | (Some("ubuntu"), Some("26.04")) => ("setup-vnc-xstartup xdg", "Create ~/.config/tigervnc/xstartup"),
            (Some("kali"), _) if report.vnc.version.as_deref() == Some("1.16.2+dfsg-1") => {
                ("setup-vnc-xstartup xdg", "Create ~/.config/tigervnc/xstartup")
            }
            _ => return Err("Use manual instructions for this TigerVNC startup path."),
        };
        if !(apt_systemd || rpm_mode.is_some()) || report.vnc.installed != Some(true)
            || !matches!(report.uid, Some(uid) if uid >= 1000)
            || report.vnc_session_file != Some(false)
            || !report.has_xfce_session()
        {
            return Err("Requires XFCE and TigerVNC for a regular SSH user without a detected startup file.");
        }
        let mut steps = vec![ActionStep {
            id: "vnc-xstartup",
            title,
            command: Cow::Borrowed(command),
            effect: if rpm_mode.is_some() {
                "Creates a new TigerVNC user configuration requesting XFCE and localhost."
            } else {
                "Creates a version-specific TigerVNC config requesting localhost and an executable XFCE startup file for the SSH user."
            },
            needs_root: false,
            undo_note: "Review the generated TigerVNC config and startup file, then remove only files still matching the generated contents.",
        }];
        let mut warnings = vec!["Experimental. Review mandatory settings and service overrides before starting TigerVNC. Verify the next session through the SSH tunnel.".into()];
        if matches!(
            report.os_id.as_deref(),
            Some("debian" | "ubuntu" | "fedora" | "almalinux" | "rocky" | "centos" | "ol" | "arch")
        ) {
            match report.vnc_display_one_mapping {
                Some(super::model::VncDisplayMapping::SshUser) => {}
                Some(super::model::VncDisplayMapping::Missing | super::model::VncDisplayMapping::Unassigned)
                    if report.vnc_display_one_template_available == Some(true) =>
                {
                    steps.insert(0, ActionStep {
                        id: "vnc-display-one-mapping",
                        title: "Map TigerVNC display :1 to the SSH user",
                        command: Cow::Borrowed("setup-vnc-display-one-mapping"),
                        effect: "Assigns free display :1 to the SSH user, preserving other mappings and backing up the existing file.",
                        needs_root: true,
                        undo_note: "Remove only the generated :1 mapping after confirming no TigerVNC service depends on it.",
                    });
                    warnings.push("An existing /etc/tigervnc/vncserver.users is backed up beside the original as .server-launcher-vnc-map-backup.*. The action refuses occupied or unsafe mappings.".into());
                }
                _ => {
                    return Err("The existing TigerVNC display mapping is not confirmed for this SSH user. Review /etc/tigervnc/vncserver.users manually.");
                }
            }
        }
        return Ok(ActionPlan {
            summary: "Configure TigerVNC XFCE startup",
            steps,
            warnings,
        });
    }
    let rpm_systemd = super::manual::rpm_rdp_packages(report).is_some()
        && report.init_system == Some(InitSystem::Systemd);
    let suse_systemd = matches!(report.os_id.as_deref(), Some("opensuse-leap" | "opensuse-tumbleweed"))
        && report.package_manager.as_deref() == Some("zypper")
        && report.init_system == Some(InitSystem::Systemd)
        && super::registry::resolve(report) == super::registry::Release::Listed;
    let alpine_openrc = report.os_id.as_deref() == Some("alpine")
        && report.package_manager.as_deref() == Some("apk")
        && report.init_system == Some(InitSystem::OpenRc)
        && super::registry::resolve(report) == super::registry::Release::Listed;
    if (!(apt_systemd
        && super::registry::apt_server_packages(report, DesktopProtocol::Rdp).is_some())
        && !rpm_systemd
        && !suse_systemd
        && !alpine_openrc)
        || protocol != DesktopProtocol::Rdp
        || report.rdp.installed != Some(true)
        || !matches!(report.uid, Some(uid) if uid != 0)
        || report.rdp_session_file != Some(false)
        || !report.has_xfce_session()
    {
        return Err("Requires a supported APT, RPM, openSUSE or Alpine target with XFCE, xrdp, and a regular SSH user without an existing startup file.");
    }
    let (command, title) = if rpm_systemd {
        ("setup-rdp-xsession el", "Create the SSH user's ~/.Xclients")
    } else if suse_systemd {
        ("setup-rdp-xsession suse", "Create the SSH user's ~/.xsession")
    } else if alpine_openrc {
        ("setup-rdp-xsession alpine", "Configure the SSH user's XFCE session")
    } else {
        ("setup-rdp-xsession debian", "Create the SSH user's ~/.xsession")
    };
    Ok(ActionPlan {
        summary: "Configure XFCE startup",
        steps: vec![ActionStep {
            id: "rdp-xsession",
            title,
            command: Cow::Borrowed(command),
            effect: "Creates an XFCE startup script for the SSH user only after confirming the installed xrdp session handoff and no existing X session file.",
            needs_root: false,
            undo_note: "Review the generated startup file and remove it manually only if it is unchanged.",
        }],
        warnings: vec![if alpine_openrc {
            "Experimental. The installed xrdp and xinit scripts must explicitly confirm the per-user session handoff; otherwise this action stops and manual setup is required.".into()
        } else if rpm_systemd {
            "Experimental. The installed Xsession may also use ~/.Xclients for other X11 logins. Review the installed handoff before consent.".into()
        } else if suse_systemd {
            "Experimental. openSUSE's Xsession may also use ~/.xsession for other X11 logins. The action verifies the installed handler before creating it.".into()
        } else {
            "Experimental. Other X11 logins for this user may also use ~/.xsession.".into()
        }],
    })
}

fn set_vnc_password(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
    apt_systemd: bool,
) -> Result<ActionPlan, &'static str> {
    let apt_release = matches!(
        (report.os_id.as_deref(), report.os_version.as_deref()),
        (Some("debian"), Some("12" | "13"))
            | (Some("ubuntu"), Some("22.04" | "24.04" | "26.04"))
    );
    let rpm_mode = vnc_session_config_mode(report);
    let rpm_ready = rpm_mode.is_some() && report.vnc_managed_session_config;
    if protocol != DesktopProtocol::Vnc
        || !((apt_release
            && apt_systemd
            && report.package_manager.as_deref() == Some("apt"))
            || rpm_ready)
        || report.vnc.installed != Some(true)
        || report.vnc_session_file != Some(true)
        || report.vnc_password_file_status != Some(super::model::VncPasswordFileStatus::Missing)
        || !matches!(report.uid, Some(uid) if uid >= 1000)
    {
        return Err("Requires an installed TigerVNC server, managed session configuration, and a missing password file for a regular user on a listed Debian, Ubuntu, Fedora, Enterprise Linux, or Alpine 3.24 host with TigerVNC 1.16 or newer.");
    }
    let mode = if let Some(rpm_mode) = rpm_mode {
        if rpm_mode == "rpm-legacy" { "legacy" } else { "xdg" }
    } else {
        match (report.os_id.as_deref(), report.os_version.as_deref()) {
            (Some("debian"), Some("12"))
            | (Some("ubuntu"), Some("22.04" | "24.04")) => "legacy",
            (Some("debian"), Some("13")) | (Some("ubuntu"), Some("26.04")) => "xdg",
            _ => unreachable!(),
        }
    };
    Ok(ActionPlan {
        summary: "Set the TigerVNC password",
        steps: vec![ActionStep {
            id: "vnc-password",
            title: "Create the SSH user's TigerVNC password file",
            command: format!("setup-vnc-password {mode}").into(),
            effect: "Stores TigerVNC's obfuscated password output in the SSH user's private password file without replacing an existing file.",
            needs_root: false,
            undo_note: "Use the TigerVNC password tool to replace this credential; remove the password file only after stopping the user's sessions.",
        }],
        warnings: vec!["TigerVNC authentication uses at most eight password characters and its stored value is obfuscated, not encrypted. The password is sent only through SSH stdin and is never saved by Server Launcher.".into()],
    })
}
