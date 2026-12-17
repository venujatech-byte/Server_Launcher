fn restrict_xrdp(
    report: &ServiceInventoryReport,
    default_ubuntu_listener: bool,
) -> Result<ActionPlan, &'static str> {
    if !default_ubuntu_listener
        || report.rdp.installed != Some(true)
        || report.rdp.unit_present != Some(true)
        || report.rdp.unit_active != Some(true)
    {
        return Err("Automatic restriction requires a running Ubuntu XRDP service with the default port setting.");
    }
    Ok(ActionPlan {
        summary: "Limit XRDP to localhost",
        steps: vec![
            ActionStep {
                id: "bind-xrdp",
                title: "Limit XRDP to localhost",
                command: Cow::Borrowed("sudo setup-bind-existing-ubuntu-xrdp"),
                effect: "Backs up xrdp.ini and changes the default port setting to 127.0.0.1:3389.",
                needs_root: true,
                undo_note: "The previous configuration is saved as xrdp.ini.server-launcher-before-loopback.",
            },
            ActionStep {
                id: "restart",
                title: "Restart XRDP to apply the listener change",
                command: Cow::Borrowed("sudo systemctl restart xrdp.service"),
                effect: "Applies the loopback configuration.",
                needs_root: true,
                undo_note: "Reconnect through the SSH tunnel.",
            },
        ],
        warnings: vec!["This may disconnect active RDP sessions. Connect through the SSH tunnel after the change.".into()],
    })
}

fn grant_xrdp_key_access(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
) -> Result<ActionPlan, &'static str> {
    if protocol != DesktopProtocol::Rdp
        || super::registry::apt_server_packages(report, DesktopProtocol::Rdp).is_none()
        || report.rdp.installed != Some(true)
        || report.xrdp_ssl_cert_member != Some(false)
    {
        return Err("Requires a listed APT target with the packaged XRDP key and missing ssl-cert membership.");
    }
    Ok(ActionPlan {
        summary: "Grant XRDP access to ssl-cert keys",
        steps: vec![ActionStep {
            id: "grant-xrdp-key-access",
            title: "Add xrdp to ssl-cert",
            command: Cow::Borrowed("sudo adduser xrdp ssl-cert"),
            effect: "Grants the XRDP service account access to keys readable by the ssl-cert group.",
            needs_root: true,
            undo_note: "Use sudo deluser xrdp ssl-cert to revoke membership. Restart the service to apply the change.",
        }],
        warnings: vec!["Experimental. This grants access to all keys readable by ssl-cert. Restart XRDP separately after saving session work.".into()],
    })
}

fn xrdp_service_plan(
    report: &ServiceInventoryReport,
    intent: Intent,
    apt_install: String,
    fresh_ubuntu_xrdp: bool,
    default_ubuntu_listener: bool,
) -> Result<ActionPlan, &'static str> {
    let apt_install = if fresh_ubuntu_xrdp {
        apt_install.replacen("sudo ", "sudo setup-fresh-ubuntu-xrdp ", 1)
    } else {
        apt_install
    };
    let (summary, commands): (
        &'static str,
        &[(&'static str, &'static str, &str, &'static str)],
    ) = match intent {
        Intent::Start => (
            "Start xrdp",
            &[(
                "start",
                "Start xrdp",
                "sudo systemctl start xrdp.service",
                "Starts xrdp now; boot behavior is unchanged.",
            )],
        ),
        Intent::Stop => (
            "Stop xrdp",
            &[(
                "stop",
                "Stop xrdp",
                "sudo systemctl stop xrdp.service",
                "Stops xrdp now; it remains enabled or disabled as before.",
            )],
        ),
        Intent::Restart => (
            "Restart xrdp",
            &[(
                "restart",
                "Restart xrdp",
                "sudo systemctl restart xrdp.service",
                "Restarts xrdp now; active remote desktop sessions may disconnect.",
            )],
        ),
        Intent::Uninstall => {
            if report.rdp.installed != Some(true) {
                return Err("xrdp is not confirmed installed. Scan again before removing it.");
            }
            let mut steps = xrdp_systemd_uninstall_steps(report)?;
            steps.push(ActionStep {
                id: "uninstall",
                title: "Uninstall xrdp",
                command: Cow::Borrowed("sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 -o APT::Get::AutomaticRemove=false remove -y xrdp"),
                effect: "Removes the xrdp package and preserves its configuration; waits up to 60 seconds for APT locks.",
                needs_root: true,
                undo_note: "Reinstall xrdp with apt-get if needed.",
            });
            return Ok(ActionPlan {
                summary: "Uninstall xrdp",
                steps,
                warnings: uninstall_warnings(report, DesktopProtocol::Rdp),
            });
        }
        Intent::UninstallReset => return Err("Use the reviewed reset planner."),
        Intent::RemoveUnusedAptDependencies => return Err("Use the explicit APT dependency selection."),
        Intent::InstallAndStart => (
            "Install and start xrdp",
            &[
                (
                    "package-index",
                    "Update package index",
                    "sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 update",
                    "Refreshes package metadata; uses noninteractive mode and waits up to 60 seconds for APT locks.",
                ),
                (
                    "install",
                    "Install xrdp",
                    apt_install.as_str(),
                    if fresh_ubuntu_xrdp {
                        "Experimental. Blocks XRDP startup while installing the packages. The guard remains in place until loopback configuration succeeds."
                    } else {
                        "Installs xrdp, its Xorg backend and D-Bus support without prompts; waits up to 60 seconds for APT locks. Automatic undo does not remove packages."
                    },
                ),
                (
                    "start",
                    "Start xrdp",
                    "sudo systemctl start xrdp.service",
                    "Starts xrdp now; boot behavior is unchanged.",
                ),
                (
                    "enable",
                    "Enable xrdp at boot",
                    "sudo systemctl enable xrdp.service",
                    "Enables xrdp for future boots; this step does not start it.",
                ),
            ],
        ),
        Intent::RestrictXrdp => return Err("Use the XRDP listener planner."),
        Intent::RestoreState => return Err("Use the reviewed restore-state planner."),
        Intent::InstallAudio | Intent::RemoveAudio => return Err("Use the xrdp audio planner."),
        Intent::InstallVncClipboard => return Err("Use the VNC clipboard planner."),
        Intent::ConfigureSession | Intent::RemoveSession => return Err("Use the session planner."),
        Intent::SetVncPassword => return Err("Use the TigerVNC password planner."),
        Intent::EnableBuilderRepository | Intent::InstallEpelRelease => return Err("Use the repository planner."),
        Intent::GrantXrdpKeyAccess => return Err("Use the XRDP key access planner."),
        Intent::InstallDesktop | Intent::RemoveDesktop | Intent::RemoveDesktopData => return Err("Use the desktop planner."),
        Intent::DisableWindowsRdp => return Err("Use the Windows RDP planner."),
    };

    if intent != Intent::InstallAndStart && report.rdp.installed != Some(true) {
        return Err("xrdp is not confirmed installed; use the install plan or manual instructions.");
    }
    if intent != Intent::InstallAndStart && report.rdp.unit_present != Some(true) {
        return Err("The xrdp systemd units are not confirmed installed; use manual instructions.");
    }

    let mut steps: Vec<_> = commands
        .iter()
        .map(|(id, title, command, effect)| ActionStep {
            id,
            title,
            command: Cow::Owned((*command).to_owned()),
            effect,
            needs_root: true,
            undo_note: match *id {
                "start" | "restart" => "The service can be stopped again.",
                "enable" => "The service can be disabled again.",
                "install" => "Package removal is not part of automatic undo.",
                _ => "No automatic undo is needed.",
            },
        })
        .collect();
    if matches!(intent, Intent::Start | Intent::Restart)
        && report.xrdp_sesman_unit_present == Some(true)
    {
        let restart = intent == Intent::Restart;
        steps.insert(0, ActionStep {
            id: "sesman",
            title: if restart { "Restart the XRDP session manager" } else { "Start the XRDP session manager" },
            command: Cow::Borrowed(if restart {
                "sudo systemctl restart xrdp-sesman.service"
            } else {
                "sudo systemctl start xrdp-sesman.service"
            }),
            effect: "Manages the session manager before the XRDP daemon.",
            needs_root: true,
            undo_note: "Review both services after the action.",
        });
    }
    if intent == Intent::Stop {
        if report.xrdp_sesman_unit_present == Some(true) {
            steps.push(ActionStep {
                id: "stop-sesman",
                title: "Stop the XRDP session manager",
                command: Cow::Borrowed("sudo systemctl stop xrdp-sesman.service"),
                effect: "Stops the session manager after the RDP listener.",
                needs_root: true,
                undo_note: "Start XRDP to accept new desktop logins.",
            });
        }
        steps.push(ActionStep {
            id: "end-xrdp-sessions",
            title: "End remaining XRDP desktop sessions",
            command: Cow::Borrowed("sudo setup-end-xrdp-sessions"),
            effect: "Ends active or disconnected logins that systemd identifies as XRDP sessions.",
            needs_root: true,
            undo_note: "Ended sessions cannot be restored. Users must sign in again.",
        });
    }
    if fresh_ubuntu_xrdp {
        steps.insert(2, ActionStep {
            id: "bind-xrdp",
            title: "Configure the new XRDP listener for loopback",
            command: Cow::Borrowed("sudo setup-bind-ubuntu-xrdp"),
            effect: "Backs up the package config and sets 127.0.0.1:3389 before releasing the startup guard.",
            needs_root: true,
            undo_note: "Review the backup before changing the listener.",
        });
    }
    Ok(ActionPlan {
        summary,
        steps,
        warnings: [
            (intent == Intent::Stop)
                .then_some("This signs out XRDP users. Unsaved work in their remote desktops may be lost."),
            (default_ubuntu_listener && matches!(intent, Intent::Start | Intent::Restart))
                .then_some(XRDP_NETWORK_START_WARNING),
            (report.uid == Some(0))
                .then_some("SSH is connected as root; commands do not need sudo in that session."),
            report
                .desktop_sessions
                .is_empty()
                .then_some("No X11 desktop session was detected. A successful RDP login may show a blank screen."),
        ]
        .into_iter()
        .flatten()
        .map(str::to_owned)
        .collect(),
    })
}

fn xrdp_systemd_uninstall_steps(
    report: &ServiceInventoryReport,
) -> Result<Vec<ActionStep>, &'static str> {
    let rdp = &report.rdp;
    let sesman = (
        report.xrdp_sesman_unit_present,
        report.xrdp_sesman_unit_active,
        report.xrdp_sesman_unit_enabled,
    );
    if rdp.unit_present.is_none()
        || rdp.unit_active.is_none()
        || rdp.unit_enabled.is_none()
        || sesman.0.is_none()
        || sesman.1.is_none()
        || sesman.2.is_none()
        || rdp.manual_process == Some(true)
        || (rdp.unit_active == Some(false) && !rdp.listeners.is_empty())
        || (sesman.1 == Some(false) && !rdp.listeners.is_empty())
    {
        return Err("Could not confirm xrdp and session-manager process and service state. Rescan and review active sessions before removing the package.");
    }
    let units = [
        (
            "xrdp.service",
            rdp.unit_present,
            rdp.unit_active,
            rdp.unit_enabled,
        ),
        (
            "xrdp-sesman.service",
            sesman.0,
            sesman.1,
            sesman.2,
        ),
    ];
    let mut steps = Vec::new();
    for (unit, present, active, enabled) in units {
        if present == Some(false) && (active != Some(false) || enabled != Some(false)) {
            return Err(
                "A missing xrdp unit has an unknown or inconsistent state. Rescan before uninstalling.",
            );
        }
        if present == Some(true) && (active.is_none() || enabled.is_none()) {
            return Err(
                "Could not confirm an installed xrdp unit state. Rescan before uninstalling.",
            );
        }
        if active == Some(true) {
            steps.push(ActionStep {
                id: if unit == "xrdp.service" {
                    "stop-xrdp"
                } else {
                    "stop-sesman"
                },
                title: if unit == "xrdp.service" {
                    "Stop xrdp"
                } else {
                    "Stop xrdp session manager"
                },
                command: format!("sudo systemctl stop {unit}").into(),
                effect: if unit == "xrdp.service" {
                    "Stops the RDP listener. Active sessions may disconnect."
                } else {
                    "Stops xrdp session processes. Active sessions may disconnect."
                },
                needs_root: true,
                undo_note: if unit == "xrdp.service" {
                    "Start xrdp again if needed."
                } else {
                    "Start the xrdp session manager again if needed."
                },
            });
        }
    }
    for (unit, present, _, enabled) in units {
        if present == Some(true) && enabled == Some(true) {
            steps.push(ActionStep {
                id: if unit == "xrdp.service" {
                    "disable-xrdp"
                } else {
                    "disable-sesman"
                },
                title: if unit == "xrdp.service" {
                    "Disable xrdp at boot"
                } else {
                    "Disable xrdp session manager at boot"
                },
                command: format!("sudo systemctl disable {unit}").into(),
                effect: if unit == "xrdp.service" {
                    "Disables the RDP listener before package removal."
                } else {
                    "Disables the session manager before package removal."
                },
                needs_root: true,
                undo_note: if unit == "xrdp.service" {
                    "Enable xrdp again if needed."
                } else {
                    "Enable the xrdp session manager again if needed."
                },
            });
        }
    }
    Ok(steps)
}

fn openrc_xrdp_plan(
    report: &ServiceInventoryReport,
    intent: Intent,
) -> Result<ActionPlan, &'static str> {
    if report.os_id.as_deref() != Some("alpine")
        || report.rdp.installed != Some(true)
        || report.rdp.unit_present != Some(true)
    {
        return Err("OpenRC actions require a detected Alpine xrdp service.");
    }
    let (id, title, command, effect) = match intent {
        Intent::Start => ("start", "Start xrdp", "sudo rc-service xrdp start", "Starts the xrdp service."),
        Intent::Stop => ("stop", "Stop xrdp", "sudo rc-service xrdp stop", "Stops xrdp and may disconnect active sessions."),
        Intent::Restart => ("restart", "Restart xrdp", "sudo rc-service xrdp restart", "Restarts xrdp and may disconnect active sessions."),
        _ => return Err("Use the manual steps for this OpenRC action."),
    };
    Ok(ActionPlan {
        summary: title,
        steps: vec![ActionStep {
            id,
            title,
            command: Cow::Borrowed(command),
            effect,
            needs_root: true,
            undo_note: "Use the reviewed Start or Stop action to change the xrdp state again.",
        }],
        warnings: vec![],
    })
}
