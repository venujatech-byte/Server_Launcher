pub(super) fn xfce_package(report: &ServiceInventoryReport) -> Option<&'static str> {
    if resolve(report) != Release::Listed {
        return None;
    }
    let id = report.os_id.as_deref()?;
    let manager = report.package_manager.as_deref()?;
    registry()?
        .targets
        .iter()
        .find(|target| {
            target.id == id
                && match (&target.family, manager) {
                    (Family::Debian, "apt") | (Family::Alpine, "apk") | (Family::Arch, "pacman") => true,
                    (Family::Suse, "zypper") => id == "opensuse-tumbleweed" || (id == "opensuse-leap" && report.os_version.as_deref() == Some("16.0")),
                    _ => false,
                }
        })?
        .xfce_package
        .as_deref()
}

pub(super) fn linux_packages(
    report: &ServiceInventoryReport,
) -> Option<(Option<&'static str>, &'static str)> {
    if resolve(report) != Release::Listed {
        return None;
    }
    let id = report.os_id.as_deref()?;
    let manager = report.package_manager.as_deref()?;
    let target = registry()?.targets.iter().find(|target| {
        target.id == id
            && match (&target.family, manager) {
                (Family::Debian, "apt")
                | (Family::Rhel, "dnf" | "yum")
                | (Family::Fedora, "dnf")
                | (Family::Suse, "zypper")
                | (Family::Arch, "pacman")
                | (Family::Alpine, "apk") => true,
                _ => false,
            }
    })?;
    let rdp_package = if manager == "yum" && matches!(&target.family, Family::Rhel) {
        target.rdp_yum_package.as_deref()
    } else {
        target.rdp_package.as_deref()
    };
    Some((rdp_package, target.vnc_package.as_deref()?))
}

pub(super) fn rpm_rdp_packages(report: &ServiceInventoryReport) -> Option<&'static str> {
    if resolve(report) != Release::Listed
        || !matches!(report.package_manager.as_deref(), Some("dnf" | "yum"))
    {
        return None;
    }
    registry()?
        .targets
        .iter()
        .find(|target| {
            target.id == report.os_id.as_deref().unwrap_or_default()
                && matches!(target.family, Family::Rhel | Family::Fedora)
        })?
        .rdp_install_packages
        .as_deref()
}

pub(super) fn rpm_rdp_install_packages(report: &ServiceInventoryReport) -> Option<String> {
    rpm_rdp_packages(report)?;
    let id = report.os_id.as_deref()?;
    let target = registry()?
        .targets
        .iter()
        .find(|target| target.id == id)?;
    if report.rpm_rdp_package_query_complete != Some(true) {
        return None;
    }
    let available = &report.rpm_rdp_available_packages;
    let packages = target.rdp_install_packages.as_deref()?;
    let selected = packages
        .split_ascii_whitespace()
        .filter(|package| available.iter().any(|candidate| candidate == package))
        .collect::<Vec<_>>();
    if selected.first().copied() != target.rdp_package.as_deref()
        || target
            .rdp_install_packages
            .as_deref()?
            .split_ascii_whitespace()
            .any(|package| {
                !target.rdp_optional_packages.iter().any(|optional| optional == package)
                    && !available.iter().any(|candidate| candidate == package)
            })
    {
        return None;
    }
    Some(selected.join(" "))
}

pub(super) fn rpm_vnc_install_package(report: &ServiceInventoryReport) -> Option<&'static str> {
    if resolve(report) != Release::Listed
        || !matches!(report.package_manager.as_deref(), Some("dnf" | "yum"))
        || report.rpm_vnc_package_query_complete != Some(true)
    {
        return None;
    }
    let package = linux_packages(report)?.1;
    report
        .rpm_vnc_available_packages
        .iter()
        .any(|available| available == package)
        .then_some(package)
}

pub(super) fn manual_note(report: &ServiceInventoryReport) -> Option<&'static str> {
    if resolve(report) != Release::Listed {
        return None;
    }
    let id = report.os_id.as_deref()?;
    registry()?
        .targets
        .iter()
        .find(|target| target.id == id)
        .map(|target| target.manual_note.as_str())
}

pub(in crate::remote_desktop) fn protocol_manual_only(
    report: &ServiceInventoryReport,
    protocol: super::super::credentials::DesktopProtocol,
) -> bool {
    use super::super::credentials::DesktopProtocol;

    if resolve(report) != Release::Listed {
        return false;
    }
    let Some(id) = report.os_id.as_deref() else {
        return false;
    };
    registry()
        .and_then(|registry| registry.targets.iter().find(|target| target.id == id))
        .is_some_and(|target| {
            let support = match protocol {
                DesktopProtocol::Rdp => &target.rdp_support,
                DesktopProtocol::Vnc => &target.vnc_support,
            };
            support == "Manual only"
        })
}

pub(super) fn apt_server_packages(
    report: &ServiceInventoryReport,
    protocol: super::super::credentials::DesktopProtocol,
) -> Option<&'static [String]> {
    use super::super::credentials::DesktopProtocol;
    if report.package_manager.as_deref() != Some("apt") || resolve(report) != Release::Listed {
        return None;
    }
    let registry = registry()?;
    let id = report.os_id.as_deref()?;
    let target = registry
        .targets
        .iter()
        .find(|target| target.id == id && matches!(target.family, Family::Debian))?;
    let packages = match protocol {
        DesktopProtocol::Rdp => &target.apt_rdp_packages,
        DesktopProtocol::Vnc => &target.apt_vnc_packages,
    };
    (!packages.is_empty()).then_some(packages)
}

pub(in crate::remote_desktop) fn status_packages(
    report: &ServiceInventoryReport,
    protocol: super::super::credentials::DesktopProtocol,
) -> Vec<&'static str> {
    use super::super::credentials::DesktopProtocol;
    if let Some(packages) = apt_server_packages(report, protocol)
        .or_else(|| apk_server_packages(report, protocol))
    {
        return packages.iter().map(String::as_str).collect();
    }
    if protocol == DesktopProtocol::Rdp {
        if let Some(packages) = rpm_rdp_packages(report) {
            return packages.split_ascii_whitespace().collect();
        }
    }
    let Some((rdp, vnc)) = linux_packages(report) else {
        return Vec::new();
    };
    match protocol {
        DesktopProtocol::Rdp => rdp.into_iter().collect(),
        DesktopProtocol::Vnc => vec![vnc],
    }
}

pub(super) fn apk_server_packages(
    report: &ServiceInventoryReport,
    protocol: super::super::credentials::DesktopProtocol,
) -> Option<&'static [String]> {
    use super::super::credentials::DesktopProtocol;
    if report.package_manager.as_deref() != Some("apk") || resolve(report) != Release::Listed {
        return None;
    }
    let target = registry()?.targets.iter().find(|target| {
        target.id == report.os_id.as_deref().unwrap_or_default()
            && matches!(target.family, Family::Alpine)
    })?;
    let packages = match protocol {
        DesktopProtocol::Rdp => &target.apk_rdp_packages,
        DesktopProtocol::Vnc => &target.apk_vnc_packages,
    };
    (!packages.is_empty()).then_some(packages)
}
