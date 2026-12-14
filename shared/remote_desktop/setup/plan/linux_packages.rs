fn alpine_install_plan(summary: &'static str, packages: &str) -> ActionPlan {
    let prefix = format!("sudo {}", super::registry::ALPINE_APK_PREFIX);
    ActionPlan {
        summary,
        steps: vec![
            ActionStep {
                id: "package-index",
                title: "Check Alpine package availability",
                command: format!("{prefix} --simulate add {packages}").into(),
                effect: "Checks dependency resolution using the official stable repositories.",
                needs_root: true,
                undo_note: "This simulation does not install packages.",
            },
            ActionStep {
                id: "install",
                title: summary,
                command: format!("{prefix} add {packages}").into(),
                effect: "Uses official Alpine 3.24 Main and Community for this transaction only.",
                needs_root: true,
                undo_note: "Review package ownership before removing installed packages.",
            },
        ],
        warnings: vec!["Experimental. This uses Alpine Community without modifying the host repository configuration. It does not configure or start a remote session.".into()],
    }
}

fn linux_package_plan(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
    intent: Intent,
) -> Result<ActionPlan, &'static str> {
    let (rdp, vnc, _) = super::manual::linux_packages(report)
        .ok_or("No supported package profile matches this distribution and package manager.")?;
    let package = match protocol {
        DesktopProtocol::Vnc if intent == Intent::Uninstall
            && matches!(report.package_manager.as_deref(), Some("dnf" | "yum")) =>
        {
            let mut confirmed = ["tigervnc-server", "tigervnc-x11-server", "tigervnc-server-minimal"]
                .into_iter()
                .filter(|package| report.installed_packages.iter().any(|entry| entry.name == *package));
            let package = confirmed.next().unwrap_or(vnc);
            if confirmed.next().is_some() {
                return Err("Multiple TigerVNC server packages were detected. Review their dependencies in the manual uninstall instructions.");
            }
            package
        }
        DesktopProtocol::Rdp if intent == Intent::Uninstall && rdp.is_none()
            && matches!((report.os_id.as_deref(), report.package_manager.as_deref()),
                (Some("arch"), Some("pacman")) | (Some("amzn"), Some("dnf")))
            && report.installed_packages.iter().any(|package| package.name == "xrdp") => "xrdp",
        DesktopProtocol::Rdp => rdp.ok_or("Use the manual instructions for this xrdp package.")?,
        DesktopProtocol::Vnc => vnc,
    };
    if report.os_id.as_deref() == Some("ol")
        && protocol == DesktopProtocol::Rdp
        && matches!(intent, Intent::InstallAndStart)
    {
        let expected = match report.os_version.as_deref().and_then(|version| version.split('.').next()) {
            Some("8") => "ol8_developer_EPEL",
            Some("9") => "ol9_developer_EPEL",
            _ => return Err("Use the manual instructions for this Oracle Linux release."),
        };
        if !report.enabled_extra_repositories.as_deref()
            .is_some_and(|repos| repos.split(", ").any(|repo| repo == expected))
        {
            return Err("Enable the release-specific Oracle developer EPEL repository and scan again.");
        }
    }
    let service = report.service(protocol);
    match (intent, service.installed) {
        (Intent::InstallAndStart, Some(false)) | (Intent::Uninstall, Some(true)) => {}
        _ => return Err("Scan again to confirm the package state before changing it."),
    }
    let opensuse_vnc = protocol == DesktopProtocol::Vnc
        && matches!(report.os_id.as_deref(), Some("opensuse-leap" | "opensuse-tumbleweed"))
        && report.package_manager.as_deref() == Some("zypper")
        && report.init_system == Some(InitSystem::Systemd)
        && super::registry::resolve(report) == super::registry::Release::Listed;
    if opensuse_vnc {
        match intent {
            Intent::InstallAndStart => {
                let mut warnings = vec!["Experimental. Review the Zypper transaction for Xvnc and the SSH audio tools. Configure the openSUSE session and service manually.".into()];
                if report.os_id.as_deref() == Some("opensuse-tumbleweed") {
                    warnings.push("Tumbleweed is rolling; package availability and transaction effects depend on the host's configured repository snapshot.".into());
                }
                return Ok(ActionPlan {
                    summary: "Install openSUSE Xvnc server package",
                    steps: vec![
                        ActionStep {
                            id: "package-preview",
                            title: "Preview the Xvnc package transaction",
                            command: format!("sudo zypper --non-interactive install --no-recommends --no-force-resolution --dry-run {package} pulseaudio-utils xclip").into(),
                            effect: "Checks the configured repository and dependency solution without installing packages.",
                            needs_root: true,
                            undo_note: "The dry run does not change installed packages.",
                        },
                        ActionStep {
                            id: "install",
                            title: "Install the Xvnc server package",
                            command: format!("sudo zypper --non-interactive install --no-recommends --no-force-resolution {package} pulseaudio-utils xclip").into(),
                            effect: "Installs Xvnc, SSH audio tools, and xclip for clipboard image sharing.",
                            needs_root: true,
                            undo_note: "Review the package transaction before using the explicit Uninstall action.",
                        },
                    ],
                    warnings,
                });
            }
            Intent::Uninstall => {
                if report.package_scan_complete != Some(true)
                    || !report.installed_packages.iter().any(|installed| installed.name == package)
                    || !service.listener_scan_complete
                    || !service.listeners.is_empty()
                    || !service.displays.is_empty()
                    || service.manual_process != Some(false)
                    || !(service.unit_present == Some(false)
                        || (service.unit_present == Some(true)
                            && service.unit_active == Some(false)
                            && service.unit_enabled == Some(false)))
                {
                    return Err("Removal requires a complete package and listener scan, no VNC process or display, and no active or enabled VNC unit. Stop sessions and rescan.");
                }
                return Ok(ActionPlan {
                    summary: "Uninstall openSUSE Xvnc server package",
                    steps: vec![
                        ActionStep {
                            id: "rpm-removal-check",
                            title: "Check single-package removal",
                            command: format!("sudo rpm -e --test {package}").into(),
                            effect: "Checks whether RPM can remove only the selected Xvnc package before any removal occurs.",
                            needs_root: true,
                            undo_note: "The test transaction does not remove packages.",
                        },
                        ActionStep {
                            id: "uninstall",
                            title: "Remove the Xvnc server package",
                            command: format!("sudo rpm -e {package}").into(),
                            effect: "Removes only the selected package; RPM refuses if another installed package requires it.",
                            needs_root: true,
                            undo_note: "Reinstall the Xvnc package from the configured repositories if needed.",
                        },
                    ],
                    warnings: uninstall_warnings(report, DesktopProtocol::Vnc),
                });
            }
            _ => return Err("Configure and manage openSUSE VNC sessions and services manually."),
        }
    }
    if report.os_id.as_deref() == Some("alpine") && intent == Intent::InstallAndStart {
        if report.init_system != Some(InitSystem::OpenRc) {
            return Err("The Alpine remote desktop package recipe requires OpenRC.");
        }
        let mut packages = super::registry::apk_server_packages(report, protocol)
            .ok_or("The registry has no pinned stable Alpine package recipe for this component.")?
            .join(" ");
        if protocol == DesktopProtocol::Vnc {
            packages.push_str(" pulseaudio-utils xclip");
        }
        return Ok(alpine_install_plan(
            match protocol {
                DesktopProtocol::Rdp => "Install Alpine XRDP",
                DesktopProtocol::Vnc => "Install Alpine TigerVNC",
            },
            &packages,
        ));
    }
    if intent == Intent::Uninstall {
        if protocol == DesktopProtocol::Vnc
            && (!service.listener_scan_complete
                || !service.listeners.is_empty()
                || !service.displays.is_empty()
                || service.manual_process != Some(false)
                || !(service.unit_present == Some(false)
                    || (service.unit_active == Some(false)
                        && service.unit_enabled == Some(false))))
        {
            return Err("Stop VNC sessions and disable its service before removing the package. Then rescan.");
        }
        if protocol == DesktopProtocol::Rdp
            && report.init_system == Some(InitSystem::Systemd)
        {
            xrdp_systemd_uninstall_steps(report)?;
        }
        if protocol == DesktopProtocol::Rdp
            && report.init_system == Some(InitSystem::OpenRc)
            && (service.unit_present.is_none()
                || service.unit_active.is_none()
                || service.unit_enabled.is_none()
                || service.manual_process == Some(true)
                || (service.unit_active == Some(false) && !service.listeners.is_empty()))
        {
            return Err("Could not confirm the OpenRC xrdp process and service state. Review active sessions before removing the package.");
        }
        if protocol == DesktopProtocol::Rdp
            && report.init_system != Some(InitSystem::Systemd)
            && report.init_system != Some(InitSystem::OpenRc)
            && (!service.listeners.is_empty()
                || service.manual_process == Some(true)
                || !(service.unit_present == Some(false)
                    || (service.unit_active == Some(false)
                        && service.unit_enabled == Some(false))))
        {
            return Err("Stop xrdp and disable its service before removing the package. Then rescan.");
        }
    }

    let command = match (report.package_manager.as_deref(), intent) {
        (Some("dnf"), Intent::InstallAndStart) => "sudo dnf -y install",
        (Some("yum"), Intent::InstallAndStart) => "sudo yum -y install",
        (Some("zypper"), Intent::InstallAndStart) => "sudo zypper --non-interactive install",
        (Some("dnf" | "yum" | "zypper"), Intent::Uninstall) => "sudo rpm -e",
        (Some("pacman"), Intent::InstallAndStart) => "sudo pacman -S --needed --noconfirm",
        (Some("pacman"), Intent::Uninstall) => "sudo pacman -R --noconfirm",
        (Some("apk"), Intent::InstallAndStart) => "sudo apk add",
        (Some("apk"), Intent::Uninstall) => "sudo apk --no-network del",
        _ => return Err("Use the manual steps for this package action."),
    };
    let (id, title, effect) = match intent {
        Intent::InstallAndStart => ("install", "Install server package", "Installs the server from the configured repositories. Configure and start the service after installation."),
        Intent::Uninstall => ("uninstall", "Remove server package", "Removes the selected package without an explicit orphan cleanup or purge."),
        _ => return Err("Use the manual steps for this package action."),
    };
    let mut steps = Vec::new();
    if command == "sudo rpm -e" {
        // RPM checks dependents without asking a solver to remove them.
        steps.push(ActionStep {
            id: "rpm-removal-check",
            title: "Check single-package removal",
            command: format!("sudo rpm -e --test {package}").into(),
            effect: "Checks whether RPM can remove just the selected package before stopping services.",
            needs_root: true,
            undo_note: "The test transaction does not remove packages.",
        });
    }
    if intent == Intent::Uninstall
        && protocol == DesktopProtocol::Rdp
        && report.init_system == Some(InitSystem::Systemd)
    {
        steps.extend(xrdp_systemd_uninstall_steps(report)?);
    }
    if intent == Intent::Uninstall
        && protocol == DesktopProtocol::Rdp
        && report.init_system == Some(InitSystem::OpenRc)
        && service.unit_present == Some(true)
    {
        if service.unit_active == Some(true) {
            steps.push(ActionStep {
                id: "stop",
                title: "Stop xrdp",
                command: Cow::Borrowed("sudo rc-service xrdp stop"),
                effect: "Stops xrdp and may disconnect active sessions.",
                needs_root: true,
                undo_note: "Start xrdp again if needed.",
            });
        }
        if service.unit_enabled == Some(true) {
            steps.push(ActionStep {
                id: "disable",
                title: "Disable xrdp at boot",
                command: Cow::Borrowed("sudo rc-update del xrdp"),
                effect: "Removes xrdp from OpenRC runlevels before removing the package.",
                needs_root: true,
                undo_note: "Add xrdp to its prior OpenRC runlevel if needed.",
            });
        }
    }
    let packages = if protocol == DesktopProtocol::Vnc && intent == Intent::InstallAndStart
        && matches!(report.package_manager.as_deref(), Some("dnf" | "yum"))
    {
        super::registry::rpm_vnc_install_package(report)
            .ok_or("The selected TigerVNC package is not confirmed in the cache-only repository scan. Refresh package metadata and scan again.")?
            .to_owned()
    } else if protocol == DesktopProtocol::Rdp
        && intent == Intent::InstallAndStart
        && super::registry::rpm_rdp_packages(report).is_some()
    {
        super::registry::rpm_rdp_install_packages(report).ok_or(
            "A cache-only repository scan could not confirm the required XRDP packages. Refresh the package metadata and scan again.",
        )?
    } else {
        package.to_owned()
    };
    let packages = if protocol == DesktopProtocol::Vnc && intent == Intent::InstallAndStart {
        let audio = if report.package_manager.as_deref() == Some("pacman") { "libpulse" } else { "pulseaudio-utils" };
        format!("{packages} {audio} xclip")
    } else { packages };
    steps.push(ActionStep {
        id,
        title,
        command: Cow::Owned(format!("{command} {packages}")),
        effect,
        needs_root: true,
        undo_note: "Package changes are not reversed by service-state undo.",
    });
    let mut warnings = uninstall_warnings(report, protocol);
    if command == "sudo rpm -e" {
        warnings.push(format!("Confirm removal of {package}, which may have been installed outside Server Launcher. RPM will reject removal if another installed package requires it."));
    }
    if command == "sudo apk --no-network del" {
        warnings.push("Experimental. APK may remove dependencies with the selected package. A simulation must confirm every proposed purge is recorded for this component and is not shared with another component; otherwise nothing will be removed.".into());
    }
    Ok(ActionPlan {
        summary: title,
        steps,
        warnings,
    })
}
