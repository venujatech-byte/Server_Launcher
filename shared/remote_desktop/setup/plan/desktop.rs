fn install_desktop(report: &ServiceInventoryReport) -> Result<ActionPlan, &'static str> {
    if report.package_scan_complete != Some(true) {
        return Err("The package inventory is incomplete. Scan again before installing the desktop.");
    }
    if report.has_xfce_session() {
        return Err("An XFCE desktop session is already available.");
    }
    let dnf_program = match (report.os_id.as_deref(), report.package_manager.as_deref()) {
        (Some("fedora"), Some("dnf")) => Some("dnf5"),
        (Some("almalinux" | "rocky" | "centos" | "ol"), Some("dnf")) => Some("dnf"),
        (Some("almalinux" | "rocky" | "centos" | "ol"), Some("yum")) => Some("yum"),
        _ => None,
    };
    if let Some(program) = dnf_program.filter(|_| super::registry::resolve(report) == super::registry::Release::Listed) {
        let group = match report.dnf_xfce_group.as_deref() {
            Some("xfce-desktop-environment") if program == "dnf5" => "xfce-desktop-environment",
            Some("xfce-desktop") => "xfce-desktop",
            _ => return Err("The scan could not find an XFCE group in the package manager cache. See Manual steps."),
        };
        return Ok(ActionPlan {
            summary: "Install XFCE desktop",
            steps: vec![ActionStep {
                id: "install",
                title: "Install the discovered XFCE group",
                command: format!("sudo {program} -y group install {group}").into(),
                effect: "Installs XFCE using the configured repositories.",
                needs_root: true,
                undo_note: "Review the package manager transaction history before removing desktop packages.",
            }],
            warnings: vec!["Experimental. Installing the XFCE group can require significant disk space.".into()],
        });
    }
    let package = super::registry::xfce_package(report)
        .ok_or("Use the manual XFCE instructions for this distribution.")?;
    if report.package_manager.as_deref() == Some("apk") {
        if report.init_system != Some(InitSystem::OpenRc) {
            return Err("The Alpine XFCE recipe requires detected OpenRC.");
        }
        return Ok(alpine_install_plan("Install Alpine XFCE desktop", &format!("{package} dbus-x11")));
    }
    if report.package_manager.as_deref() == Some("pacman") {
        return Ok(ActionPlan {
            summary: "Install Arch XFCE desktop",
            steps: vec![ActionStep {
                id: "install",
                title: "Install the XFCE package group",
                command: format!("sudo pacman -S --needed --noconfirm extra/{package}").into(),
                effect: "Installs the XFCE group from the configured Extra repository using the existing package database.",
                needs_root: true,
                undo_note: "Review pacman's transaction log before removing any desktop packages.",
            }],
            warnings: vec!["Experimental. Run a full Arch system update separately if the host is out of date. This action does not configure or start a desktop session.".into()],
        });
    }
    if report.package_manager.as_deref() == Some("zypper") {
        let command = "sudo zypper --non-interactive install --no-force-resolution --type pattern";
        return Ok(ActionPlan {
            summary: "Install openSUSE XFCE desktop",
            steps: vec![
                ActionStep {
                    id: "desktop-preview",
                    title: "Check the XFCE pattern transaction",
                    command: format!("{command} --dry-run {package}").into(),
                    effect: "Checks dependency resolution using the configured repositories.",
                    needs_root: true,
                    undo_note: "The dry run does not install packages.",
                },
                ActionStep {
                    id: "install",
                    title: "Install the XFCE pattern",
                    command: format!("{command} {package}").into(),
                    effect: "Installs the XFCE pattern using the configured repositories.",
                    needs_root: true,
                    undo_note: "Review the zypper transaction history before removing desktop packages.",
                },
            ],
            warnings: vec!["Experimental. This installs desktop packages. Remote session setup is a separate action.".into()],
        });
    }
    Ok(ActionPlan {
        summary: "Install XFCE desktop",
        steps: vec![ActionStep {
            id: "install",
            title: "Install XFCE and D-Bus support",
            command: format!("sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 --no-remove install -y {package} dbus-x11").into(),
            effect: "Installs XFCE from configured APT repositories. Aborts if APT requires package removal.",
            needs_root: true,
            undo_note: "Review the package manager transaction history before removing desktop packages.",
        }],
        warnings: vec!["Experimental. A desktop install can require significant disk space. It does not start or configure a remote session.".into()],
    })
}

pub(crate) fn build_desktop_removal_plan(
    report: &ServiceInventoryReport,
    packages: &[String],
    delete_data: bool,
) -> Result<ActionPlan, &'static str> {
    let delete_settings = ActionStep {
        id: "delete-xfce-data",
        title: "Delete the SSH user’s XFCE settings",
        command: Cow::Borrowed("setup-delete-xfce-data"),
        effect: "Deletes only this regular user’s default XFCE settings directory after validating its path and ownership.",
        needs_root: false,
        undo_note: "Restore a backup to recover preferences, panels and shortcuts.",
    };
    if delete_data && !matches!(report.uid, Some(uid) if uid >= 1000) {
        return Err("Connect as the regular XFCE desktop user to delete that user's settings.");
    }
    if delete_data && packages.is_empty()
        && super::registry::resolve(report) == super::registry::Release::Listed
        && report.xfce_removal_verified()
        && report.xfce_settings_present == Some(true)
    {
        return Ok(ActionPlan {
            summary: "Delete leftover XFCE settings",
            steps: vec![delete_settings],
            warnings: vec!["This permanently deletes the SSH user’s XFCE preferences. Back them up if needed.".into()],
        });
    }
    if super::registry::resolve(report) != super::registry::Release::Listed
        || report.package_scan_complete != Some(true)
        || packages.is_empty()
        || packages.iter().any(|package| {
            !super::model::XFCE_REMOVAL_PACKAGES.contains(&package.as_str())
                || !report.installed_packages.iter().any(|installed| installed.name == *package)
        })
    {
        return Err("Automatic removal needs a listed release and a complete scan that identifies installed XFCE packages.");
    }
    let manager = report.package_manager.as_deref();
    let command = match manager {
        Some("apt") => "sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 -o APT::Get::AutomaticRemove=false remove -y",
        Some("dnf" | "yum" | "zypper") => "sudo rpm -e",
        Some("pacman") => "sudo pacman -R --noconfirm",
        Some("apk") if packages.first().is_some_and(|package| package == "xfce4") => "sudo apk --no-network del",
        _ => return Err("Use the manual XFCE removal instructions for this package manager or installation."),
    };
    if [&report.rdp, &report.vnc].iter().any(|service| {
        !service.listener_scan_complete
            || !service.listeners.is_empty()
            || !service.displays.is_empty()
            || service.manual_process == Some(true)
            || !(service.unit_active == Some(false)
                || (service.unit_present == Some(false) && service.unit_active.is_none()))
    }) || (report.init_system == Some(InitSystem::Systemd) && report.xrdp_sesman_unit_active != Some(false))
    {
        return Err("Stop both remote desktop services and sessions, then scan again before removing XFCE.");
    }
    let targets = packages.join(" ");
    let mut steps = vec![ActionStep {
        id: "check-xfce-sessions",
        title: "Check that XFCE sessions are logged out",
        command: Cow::Borrowed("sudo setup-check-xfce-sessions"),
        effect: "Blocks removal when a running XFCE session is detected.",
        needs_root: true,
        undo_note: "This check does not change the host.",
    }];
    if matches!(manager, Some("dnf" | "yum" | "zypper")) {
        steps.push(ActionStep {
            id: "rpm-removal-check",
            title: "Preview the exact XFCE RPM removal",
            command: format!("sudo rpm -e --test {targets}").into(),
            effect: "Checks dependencies without removing packages.",
            needs_root: true,
            undo_note: "The test transaction does not change the host.",
        });
    }
    if manager == Some("pacman") {
        steps.push(ActionStep {
            id: "pacman-removal-check",
            title: "Preview XFCE removal",
            command: format!("sudo pacman -R --print {targets}").into(),
            effect: "Shows the planned packages without removing them.",
            needs_root: true,
            undo_note: "The preview does not change the host.",
        });
    }
    steps.push(ActionStep {
        id: "uninstall",
        title: "Remove the detected XFCE packages",
        command: format!("{command} {targets}").into(),
        effect: "Removes the reviewed XFCE packages without requesting autoremove or deleting user settings.",
        needs_root: true,
        undo_note: "Reinstall the packages if you need XFCE again.",
    });
    if delete_data {
        steps.push(delete_settings);
    }
    Ok(ActionPlan {
        summary: if delete_data { "Uninstall XFCE & Delete Data" } else { "Uninstall XFCE" },
        steps,
        warnings: vec!["The listed packages may have been installed outside Server Launcher. Removing XFCE can make local and remote desktop sessions unusable.".into()],
    })
}

pub(crate) fn with_xfce_sign_out(mut plan: ActionPlan) -> ActionPlan {
    plan.steps.insert(0, ActionStep {
        id: "sign-out-xfce",
        title: "Sign out confirmed graphical XFCE sessions",
        command: Cow::Borrowed("sudo setup-sign-out-xfce"),
        effect: "Ends confirmed XFCE graphical sessions registered with systemd-logind. SSH sessions stay connected. Unsaved desktop work may be lost.",
        needs_root: true,
        undo_note: "Users can sign in again if a desktop remains installed.",
    });
    plan.warnings.push("Save work in every XFCE desktop before confirming. Uninstall stops if any XFCE session cannot be signed out safely.".into());
    plan
}
