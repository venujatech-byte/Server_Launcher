fn remove_audio(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
) -> Result<ActionPlan, &'static str> {
    let package = match report.xrdp_audio_package.as_deref() {
        Some(package @ ("pipewire-module-xrdp" | "pulseaudio-module-xrdp"))
            if protocol == DesktopProtocol::Rdp
                && matches!(report.package_manager.as_deref(), Some("apt" | "dnf" | "yum"))
                && report.xrdp_audio_installed == Some(true) => package,
        _ => return Err("Scan again to identify a single installed RDP audio package."),
    };
    let steps = if report.package_manager.as_deref() == Some("apt") {
        vec![ActionStep {
            id: "uninstall",
            title: "Remove the selected xrdp audio package",
            command: format!("sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 -o APT::Get::AutomaticRemove=false remove -y {package}").into(),
            effect: "Removes the selected audio package if APT confirms it is the only change.",
            needs_root: true,
            undo_note: "Reinstall the module from the same repository if needed.",
        }]
    } else {
        vec![
            ActionStep {
                id: "rpm-removal-check",
                title: "Check single-package audio removal",
                command: format!("sudo rpm -e --test {package}").into(),
                effect: "Checks that RPM can remove only the selected audio module.",
                needs_root: true,
                undo_note: "The test transaction does not remove packages.",
            },
            ActionStep {
                id: "uninstall",
                title: "Remove the selected xrdp audio package",
                command: format!("sudo rpm -e {package}").into(),
                effect: "Removes only the selected audio module package.",
                needs_root: true,
                undo_note: "Reinstall the module from the same repository if needed.",
            },
        ]
    };
    Ok(ActionPlan {
        summary: "Uninstall xrdp audio",
        steps,
        warnings: vec![format!("The {package} package may have been installed outside Server Launcher. Confirm that you want to remove it. New RDP sessions may have no audio.")],
    })
}

fn install_audio(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
) -> Result<ActionPlan, &'static str> {
    if protocol != DesktopProtocol::Rdp
        || report.rdp.installed != Some(true)
        || !matches!(report.package_manager.as_deref(), Some("apt" | "dnf" | "yum"))
        || report.init_system != Some(InitSystem::Systemd)
        || report.xrdp_audio_installed != Some(false)
    {
        return Err("Audio installation requires a detected xrdp server and an available matching audio module.");
    }
    if !report.uid.is_some_and(|uid| uid != 0) || report.rdp_session_file != Some(true) {
        return Err("Automatic audio installation requires a configured XRDP session for the regular SSH user. See Manual steps for other desktop users.");
    }
    if report.audio_stack.is_none() {
        return Err("The SSH user's active sound server could not be identified. Check the intended XRDP session in Manual steps.");
    }
    let command = match (report.audio_stack.as_deref(), report.xrdp_audio_candidate.as_deref()) {
        (Some("PipeWire"), Some("pipewire-module-xrdp")) => "pipewire-module-xrdp",
        (Some("PulseAudio"), Some("pulseaudio-module-xrdp")) => "pulseaudio-module-xrdp",
        _ => return Err("No supported audio module is available from the host's configured repositories."),
    };
    let command = match report.package_manager.as_deref() {
        Some("apt") => Cow::Owned(format!("sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 --no-remove install -y {command}")),
        Some("dnf") => Cow::Owned(format!("sudo dnf -y install {command}")),
        Some("yum") => Cow::Owned(format!("sudo yum -y install {command}")),
        _ => return Err("Use the manual RDP audio instructions for this package manager."),
    };
    Ok(ActionPlan {
        summary: "Install xrdp audio",
        steps: vec![ActionStep {
            id: "install",
            title: "Install the xrdp session audio module",
            command,
            effect: "Installs the matching sound module. It loads in a new xrdp desktop login.",
            needs_root: true,
            undo_note: "Remove the audio module manually if it is no longer needed.",
        }],
        warnings: vec![
            "The scan checked the SSH user's sound server. Confirm that the intended XRDP desktop uses the same sound server before running this action.".into(),
            "Save open work, sign out, and start a new xrdp login to load the module and test playback.".into(),
        ],
    })
}
