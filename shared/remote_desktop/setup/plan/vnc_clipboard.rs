pub(super) fn vnc_clipboard_package_command(report: &ServiceInventoryReport) -> Option<&'static str> {
    match report.package_manager.as_deref()? {
        "apt" => Some("sudo apt-get --no-remove install -y xclip"),
        "dnf" => Some("sudo dnf -y install xclip"),
        "yum" => Some("sudo yum -y install xclip"),
        "zypper" => Some("sudo zypper --non-interactive install --no-recommends --no-force-resolution xclip"),
        "pacman" => Some("sudo pacman -S --needed --noconfirm xclip"),
        "apk" => Some("sudo apk add xclip"),
        _ => None,
    }
}

fn install_vnc_clipboard(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
) -> Result<ActionPlan, &'static str> {
    if protocol != DesktopProtocol::Vnc
        || report.os_id.as_deref() == Some("windows")
        || super::registry::resolve(report) != super::registry::Release::Listed
        || report.package_scan_complete != Some(true)
        || report.installed_packages.iter().any(|package| package.name == "xclip")
    {
        return Err("Scan a supported VNC host with xclip missing to install clipboard image support.");
    }
    let command = vnc_clipboard_package_command(report).ok_or("Use the manual steps to install xclip.")?;
    Ok(ActionPlan {
        summary: "Install VNC clipboard image support",
        steps: vec![ActionStep {
            id: "install",
            title: "Install xclip",
            command: Cow::Borrowed(command),
            effect: "Installs the X11 clipboard tool used to share images over SSH.",
            needs_root: true,
            undo_note: "The tool can be removed separately with the package manager.",
        }],
        warnings: vec![],
    })
}
