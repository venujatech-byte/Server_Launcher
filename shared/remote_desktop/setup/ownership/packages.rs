pub(crate) fn owned_desktop_packages(
    host: &SshRemoteHost,
    report: &ServiceInventoryReport,
) -> Result<Vec<String>, String> {
    if report.package_scan_complete != Some(true) {
        return Ok(Vec::new());
    }
    let path = ownership_path()?;
    let _guard = OWNERSHIP_LOCK
        .lock()
        .map_err(|_| "Local package ownership data is unavailable.".to_string())?;
    let file = match fs::metadata(&path) {
        Ok(metadata) if metadata.len() <= MAX_FILE_BYTES => serde_json::from_slice::<OwnershipFile>(
            &fs::read(&path)
                .map_err(|error| format!("Could not read local package ownership data: {error}"))?,
        )
        .map_err(|error| format!("Could not read local package ownership data: {error}"))?,
        Ok(_) => return Err("Local package ownership data exceeds its safety limit.".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("Could not read local package ownership data: {error}")),
    };
    if file.version != 1 {
        return Err("Local package ownership data uses an unsupported version.".into());
    }
    let Some(entry) = file
        .hosts
        .iter()
        .find(|entry| {
            entry.host_id == host.id
                && entry.host == host.host
                && entry.ssh_port == host.port
                && entry.ssh_user == host.user
                && Some(entry.os_id.as_str()) == report.os_id.as_deref()
                && Some(entry.os_version.as_str()) == report.os_version.as_deref()
        })
    else {
        return Ok(Vec::new());
    };
    let desktop = entry.components.iter().find(|component| component.component == "desktop");
    Ok(XFCE_REMOVAL_PACKAGES.iter().copied().filter(|package| {
        report.installed_packages.iter().any(|installed| installed.name == *package)
            && (desktop.is_some_and(|component| component.packages.iter().any(|owned| owned.name == *package))
                || (matches!(*package, "xfce4" | "kali-desktop-xfce")
                    && entry.packages.iter().any(|owned| owned.name == *package)))
    }).map(str::to_owned).collect())
}

pub(crate) fn owned_component_companions(
    host: &SshRemoteHost,
    report: &ServiceInventoryReport,
    protocol: super::super::credentials::DesktopProtocol,
) -> Result<Vec<String>, String> {
    use super::super::credentials::DesktopProtocol;

    if report.package_scan_complete != Some(true) {
        return Ok(Vec::new());
    }
    let primary = super::registry::linux_packages(report).and_then(|(rdp, vnc)| match protocol {
        DesktopProtocol::Rdp => rdp,
        DesktopProtocol::Vnc => Some(vnc),
    });
    let mut candidates = match report.package_manager.as_deref() {
        Some("apt") => super::registry::apt_server_packages(report, protocol)
            .map(|packages| packages.to_vec())
            .unwrap_or_default(),
        Some("apk") => super::registry::apk_server_packages(report, protocol)
            .map(|packages| packages.to_vec())
            .unwrap_or_default(),
        Some("dnf" | "yum") if protocol == DesktopProtocol::Rdp => super::registry::rpm_rdp_packages(report)
            .map(|packages| packages.split_ascii_whitespace().map(str::to_owned).collect())
            .unwrap_or_default(),
        _ => primary.into_iter().map(str::to_owned).collect(),
    };
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let path = ownership_path()?;
    let _guard = OWNERSHIP_LOCK
        .lock()
        .map_err(|_| "Local package ownership data is unavailable.".to_string())?;
    let file = match fs::metadata(&path) {
        Ok(metadata) if metadata.len() <= MAX_FILE_BYTES => serde_json::from_slice::<OwnershipFile>(
            &fs::read(&path)
                .map_err(|error| format!("Could not read local package ownership data: {error}"))?,
        )
        .map_err(|error| format!("Could not read local package ownership data: {error}"))?,
        Ok(_) => return Err("Local package ownership data exceeds its safety limit.".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("Could not read local package ownership data: {error}")),
    };
    if file.version != 1 {
        return Err("Local package ownership data uses an unsupported version.".into());
    }
    let Some(record) = file.hosts.iter().find(|entry| {
        entry.host_id == host.id
            && entry.host == host.host
            && entry.ssh_port == host.port
            && entry.ssh_user == host.user
            && Some(entry.os_id.as_str()) == report.os_id.as_deref()
            && Some(entry.os_version.as_str()) == report.os_version.as_deref()
    }) else {
        return Ok(Vec::new());
    };
    let scope = match protocol {
        DesktopProtocol::Rdp => "rdp",
        DesktopProtocol::Vnc => "vnc",
    };
    if report.package_manager.as_deref() == Some("apk") {
        append_apk_component_candidates(&mut candidates, &record.components, scope);
    }
    Ok(select_owned_companions(
        &candidates,
        primary,
        &record.packages,
        &report.installed_packages,
    ))
}

fn append_apk_component_candidates(
    candidates: &mut Vec<String>,
    components: &[ComponentPackages],
    selected: &str,
) {
    let shared = components
        .iter()
        .filter(|entry| entry.component != selected)
        .flat_map(|entry| entry.packages.iter().map(|package| package.name.as_str()))
        .collect::<HashSet<_>>();
    if let Some(component) = components.iter().find(|entry| entry.component == selected) {
        for package in &component.packages {
            if !shared.contains(package.name.as_str())
                && !candidates.iter().any(|candidate| candidate == &package.name)
            {
                candidates.push(package.name.clone());
            }
        }
    }
}

fn new_packages(
    before: &[InstalledPackage],
    after: &[InstalledPackage],
    requested: &[String],
    include_dependencies: bool,
) -> Vec<InstalledPackage> {
    after
        .iter()
        .filter(|package| {
            (include_dependencies || requested.iter().any(|name| name == &package.name))
                && !before.iter().any(|old| old.name == package.name)
        })
        .cloned()
        .collect()
}

fn select_owned_companions(
    candidates: &[String],
    primary: Option<&str>,
    owned: &[InstalledPackage],
    installed: &[InstalledPackage],
) -> Vec<String> {
    candidates
        .iter()
        .filter(|package| Some(package.as_str()) != primary)
        .filter(|package| package.as_str() != "dbus-x11")
        .filter(|package| {
            installed
                .iter()
                .any(|entry| entry.name.as_str() == package.as_str())
                && owned
                    .iter()
                    .any(|entry| entry.name.as_str() == package.as_str())
        })
        .cloned()
        .collect()
}

pub(crate) fn append_owned_removal_packages(
    plan: &mut super::plan::ActionPlan,
    packages: &[String],
) {
    let packages = packages
        .iter()
        .filter(|package| {
            !package.is_empty()
                && package.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || b"+._-".contains(&byte)
                })
        })
        .collect::<Vec<_>>();
    if packages.is_empty() {
        return;
    }
    for step in plan.steps.iter_mut().filter(|step| {
        matches!(step.id, "rpm-removal-check" | "uninstall")
    }) {
        let mut command = step.command.to_string();
        for package in &packages {
            command.push(' ');
            command.push_str(package);
        }
        step.command = command.into();
    }
}

pub(crate) fn requested_packages(command: &str) -> Vec<String> {
    // shortcut: group/pattern expansion has no explicit package list; track it after adding transaction inventory.
    let mut after_install = false;
    command
        .split_ascii_whitespace()
        .filter_map(|token| {
            if !after_install && matches!(token, "install" | "add" | "-S") {
                after_install = true;
                return None;
            }
            let package = token.strip_prefix("extra/").unwrap_or(token);
            (after_install
                && matches!(
                    package,
                    "xrdp"
                        | "xrdp-openrc"
                        | "xorgxrdp"
                        | "xrdp-selinux"
                        | "tigervnc"
                        | "tigervnc-standalone-server"
                        | "tigervnc-tools"
                        | "tigervnc-server"
                        | "tigervnc-x11-server"
                        | "tigervnc-openrc"
                        | "pipewire-module-xrdp"
                        | "pulseaudio-module-xrdp"
                        | "xorg-x11-Xvnc"
                        | "dbus-x11"
                        | "xfce4"
                        | "kali-desktop-xfce"
                ))
            .then(|| package.to_owned())
        })
        .collect()
}
