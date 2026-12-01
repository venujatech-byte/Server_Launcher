use super::model::{InstalledPackage, ServiceInventoryReport};
use crate::config::SshRemoteHost;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, io::Write, sync::Mutex};

const MAX_FILE_BYTES: u64 = 128 * 1024;
static OWNERSHIP_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct OwnershipFile {
    version: u8,
    hosts: Vec<HostPackages>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct HostPackages {
    host_id: String,
    host: String,
    ssh_port: u16,
    ssh_user: String,
    os_id: String,
    os_version: String,
    packages: Vec<InstalledPackage>,
    #[serde(default)]
    components: Vec<ComponentPackages>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct ComponentPackages {
    component: String,
    packages: Vec<InstalledPackage>,
}

pub(crate) fn record_install(
    host: &SshRemoteHost,
    before: &ServiceInventoryReport,
    after: &ServiceInventoryReport,
    requested: &[String],
    component: &str,
) -> Result<usize, String> {
    if before.package_scan_complete != Some(true)
        || after.package_scan_complete != Some(true)
        || before.os_id != after.os_id
        || before.os_version != after.os_version
    {
        return Err("Package ownership could not be verified because complete scans of the same OS release are unavailable.".into());
    }
    if !matches!(component, "rdp" | "vnc" | "desktop" | "audio") {
        return Err("The package ownership component is invalid.".into());
    }
    let apk = after.package_manager.as_deref() == Some("apk");
    let mut newly_installed = new_packages(
        &before.installed_packages,
        &after.installed_packages,
        requested,
        apk,
    );
    if newly_installed.is_empty() {
        return Ok(0);
    }
    let newly_installed_count = newly_installed.len();
    if newly_installed.len() > if apk { 512 } else { 32 } {
        return Err("The package ownership result exceeded its safety limit.".into());
    }
    let path = ownership_path()?;
    let _guard = OWNERSHIP_LOCK
        .lock()
        .map_err(|_| "Local package ownership data is unavailable.".to_string())?;
    let mut ownership = match fs::metadata(&path) {
        Ok(metadata) if metadata.len() > MAX_FILE_BYTES => {
            return Err("Local package ownership data exceeds its safety limit.".into())
        }
        Ok(_) => serde_json::from_slice::<OwnershipFile>(
            &fs::read(&path)
                .map_err(|error| format!("Could not read local package ownership data: {error}"))?,
        )
        .map_err(|error| format!("Could not read local package ownership data: {error}"))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => OwnershipFile {
            version: 1,
            hosts: Vec::new(),
        },
        Err(error) => {
            return Err(format!(
                "Could not read local package ownership data: {error}"
            ))
        }
    };
    if ownership.version != 1 {
        return Err("Local package ownership data uses an unsupported version.".into());
    }
    let host_index = ownership.hosts.iter().position(|entry| {
        entry.host_id == host.id
            && entry.host == host.host
            && entry.ssh_port == host.port
            && entry.ssh_user == host.user
    });
    let index = host_index.unwrap_or_else(|| {
        ownership.hosts.push(HostPackages {
            host_id: host.id.chars().take(256).collect(),
            host: host.host.chars().take(512).collect(),
            ssh_port: host.port,
            ssh_user: host.user.chars().take(128).collect(),
            os_id: before.os_id.clone().unwrap_or_default(),
            os_version: before.os_version.clone().unwrap_or_default(),
            packages: Vec::new(),
            components: Vec::new(),
        });
        ownership.hosts.len() - 1
    });
    let record = &mut ownership.hosts[index];
    record.os_id = before.os_id.clone().unwrap_or_default();
    record.os_version = before.os_version.clone().unwrap_or_default();
    let component_packages = newly_installed.clone();
    for package in newly_installed.drain(..) {
        if let Some(existing) = record
            .packages
            .iter_mut()
            .find(|entry| entry.name == package.name)
        {
            existing.version = package.version;
        } else {
            record.packages.push(package);
        }
    }
    let scope_index = if let Some(index) = record
        .components
        .iter_mut()
        .position(|entry| entry.component == component)
    {
        index
    } else {
        record.components.push(ComponentPackages {
            component: component.to_owned(),
            packages: Vec::new(),
        });
        record.components.len() - 1
    };
    let scoped = &mut record.components[scope_index];
    for package in component_packages {
        if let Some(existing) = scoped
            .packages
            .iter_mut()
            .find(|entry| entry.name == package.name)
        {
            existing.version = package.version;
        } else {
            scoped.packages.push(package);
        }
    }
    if ownership
        .hosts
        .iter()
        .map(|entry| entry.packages.len())
        .sum::<usize>()
        > 512
    {
        return Err("Local package ownership data reached its record limit.".into());
    }
    write_ownership(&path, &ownership)?;
    Ok(newly_installed_count)
}

pub(crate) fn forget_absent(
    host: &SshRemoteHost,
    report: &ServiceInventoryReport,
) -> Result<usize, String> {
    if report.package_scan_complete != Some(true) {
        return Err(
            "Could not update package ownership without a complete post-uninstall scan.".into(),
        );
    }
    let path = ownership_path()?;
    let _guard = OWNERSHIP_LOCK
        .lock()
        .map_err(|_| "Local package ownership data is unavailable.".to_string())?;
    let mut ownership = match fs::read(&path) {
        Ok(bytes) if bytes.len() as u64 <= MAX_FILE_BYTES => {
            serde_json::from_slice::<OwnershipFile>(&bytes)
                .map_err(|error| format!("Could not read local package ownership data: {error}"))?
        }
        Ok(_) => return Err("Local package ownership data exceeds its safety limit.".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => {
            return Err(format!(
                "Could not read local package ownership data: {error}"
            ))
        }
    };
    if ownership.version != 1 {
        return Err("Local package ownership data uses an unsupported version.".into());
    }
    let Some(record) = ownership.hosts.iter_mut().find(|entry| {
        entry.host_id == host.id
            && entry.host == host.host
            && entry.ssh_port == host.port
            && entry.ssh_user == host.user
            && Some(entry.os_id.as_str()) == report.os_id.as_deref()
            && Some(entry.os_version.as_str()) == report.os_version.as_deref()
    }) else {
        return Ok(0);
    };
    let mut removed = forget_packages(&mut record.packages, &report.installed_packages);
    for component in &mut record.components {
        removed += forget_packages(&mut component.packages, &report.installed_packages);
    }
    record.components.retain(|component| !component.packages.is_empty());
    if removed > 0 {
        write_ownership(&path, &ownership)?;
    }
    Ok(removed)
}

pub(crate) fn forget_component(
    host: &SshRemoteHost,
    report: &ServiceInventoryReport,
    component: &str,
) -> Result<usize, String> {
    if report.package_scan_complete != Some(true) {
        return Err("Could not update package ownership without a complete post-uninstall scan.".into());
    }
    let path = ownership_path()?;
    let _guard = OWNERSHIP_LOCK
        .lock()
        .map_err(|_| "Local package ownership data is unavailable.".to_string())?;
    let mut ownership = match fs::read(&path) {
        Ok(bytes) if bytes.len() as u64 <= MAX_FILE_BYTES => {
            serde_json::from_slice::<OwnershipFile>(&bytes)
                .map_err(|error| format!("Could not read local package ownership data: {error}"))?
        }
        Ok(_) => return Err("Local package ownership data exceeds its safety limit.".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => {
            return Err(format!(
                "Could not read local package ownership data: {error}"
            ))
        }
    };
    if ownership.version != 1 {
        return Err("Local package ownership data uses an unsupported version.".into());
    }
    let Some(record) = ownership.hosts.iter_mut().find(|entry| {
        entry.host_id == host.id
            && entry.host == host.host
            && entry.ssh_port == host.port
            && entry.ssh_user == host.user
            && Some(entry.os_id.as_str()) == report.os_id.as_deref()
            && Some(entry.os_version.as_str()) == report.os_version.as_deref()
    }) else {
        return Ok(0);
    };
    let removed = remove_component_packages(&mut record.components, component);
    if removed > 0 {
        write_ownership(&path, &ownership)?;
    }
    Ok(removed)
}

// Metapackages first, so the APK transaction preview can identify its root target.
pub(crate) const XFCE_REMOVAL_PACKAGES: &[&str] = &[
    "xfce4", "kali-desktop-xfce", "xfce4-meta", "xfce4-session", "xfce4-panel",
    "xfce4-settings", "xfdesktop4", "xfdesktop", "xfwm4", "xfce4-appfinder",
];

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

pub(crate) fn uninstall_warning(
    host: &SshRemoteHost,
    report: &ServiceInventoryReport,
    protocol: super::super::credentials::DesktopProtocol,
) -> String {
    let package = super::manual::linux_packages(report).and_then(|(rdp, vnc, _)| {
        if protocol == super::super::credentials::DesktopProtocol::Rdp {
            rdp
        } else {
            Some(vnc)
        }
    });
    let Some(package) = package else {
        return "Package ownership is unknown. Review the exact removal command and continue only if you explicitly choose to remove its target.".into();
    };
    let status = ownership_path().and_then(|path| {
        let _guard = OWNERSHIP_LOCK
            .lock()
            .map_err(|_| "Local package ownership data is unavailable.".to_string())?;
        match fs::metadata(&path) {
            Ok(metadata) if metadata.len() <= MAX_FILE_BYTES => {
                let file =
                    serde_json::from_slice::<OwnershipFile>(&fs::read(path).map_err(|error| {
                        format!("Could not read local package ownership data: {error}")
                    })?)
                    .map_err(|error| {
                        format!("Could not read local package ownership data: {error}")
                    })?;
                if file.version != 1 {
                    return Err("Local package ownership data uses an unsupported version.".into());
                }
                Ok(file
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
                    .is_some_and(|entry| entry.packages.iter().any(|owned| owned.name == package)))
            }
            Ok(_) => Err("Local package ownership data exceeds its safety limit.".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(format!(
                "Could not read local package ownership data: {error}"
            )),
        }
    });
    let mut notice = uninstall_notice(package, status);
    match owned_component_companions(host, report, protocol) {
        Ok(companions) if !companions.is_empty() => {
            notice.push_str(&format!(
                " Also removing these still-installed packages recorded as installed by Server Launcher: {}.",
                companions.join(", ")
            ));
        }
        Err(error) => notice.push_str(&format!(
            " Could not confirm ownership of companion packages: {error}. No companion packages are included in the removal command."
        )),
        _ => {}
    }
    notice
}

fn uninstall_notice(package: &str, status: Result<bool, String>) -> String {
    match status {
        Ok(true) => format!("Package {package} is recorded as installed by Server Launcher and is the primary removal target."),
        Ok(false) => format!("Package {package} is not recorded as installed by Server Launcher. The removal command targets it explicitly; continue only if you choose to remove this package."),
        Err(error) => format!("Could not confirm ownership of {package}: {error}. Review the exact removal command and continue only if you explicitly choose to remove it."),
    }
}

fn ownership_path() -> Result<std::path::PathBuf, String> {
    Ok(super::history::state_directory()?.join("remote-service-package-ownership.json"))
}

fn write_ownership(path: &std::path::Path, ownership: &OwnershipFile) -> Result<(), String> {
    let directory = path
        .parent()
        .ok_or("The package ownership path has no parent folder.")?;
    fs::create_dir_all(directory)
        .map_err(|error| format!("Could not create package ownership folder: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700))
            .map_err(|error| format!("Could not protect package ownership folder: {error}"))?;
    }
    let mut temporary = tempfile::NamedTempFile::new_in(directory)
        .map_err(|error| format!("Could not stage package ownership data: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temporary
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("Could not protect package ownership data: {error}"))?;
    }
    let contents = serde_json::to_vec(ownership)
        .map_err(|error| format!("Could not encode package ownership data: {error}"))?;
    if contents.len() as u64 > MAX_FILE_BYTES {
        return Err("Local package ownership data reached its safety limit.".into());
    }
    temporary
        .write_all(&contents)
        .and_then(|()| temporary.as_file().sync_all())
        .map_err(|error| format!("Could not write package ownership data: {error}"))?;
    temporary
        .persist(path)
        .map_err(|error| format!("Could not replace package ownership data: {}", error.error))?;
    Ok(())
}

fn forget_packages(owned: &mut Vec<InstalledPackage>, installed: &[InstalledPackage]) -> usize {
    let previous = owned.len();
    owned.retain(|package| installed.iter().any(|current| current.name == package.name));
    previous - owned.len()
}

fn remove_component_packages(components: &mut Vec<ComponentPackages>, component: &str) -> usize {
    let Some(index) = components.iter().position(|entry| entry.component == component) else {
        return 0;
    };
    components.remove(index).packages.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_allowlisted_install_targets_are_owned() {
        assert_eq!(
            requested_packages("sudo apt-get install -y xrdp xorgxrdp"),
            vec!["xrdp", "xorgxrdp"]
        );
        assert_eq!(
            requested_packages("sudo dnf -y install xrdp xorgxrdp"),
            vec!["xrdp", "xorgxrdp"]
        );
        assert_eq!(
            requested_packages("sudo apt-get install -y xfce4 dbus-x11"),
            vec!["xfce4", "dbus-x11"]
        );
        assert_eq!(
            requested_packages("sudo apt-get install -y pipewire-module-xrdp"),
            vec!["pipewire-module-xrdp"]
        );
        assert_eq!(
            requested_packages("sudo dnf -y install pulseaudio-module-xrdp"),
            vec!["pulseaudio-module-xrdp"]
        );
        assert_eq!(
            requested_packages("sudo apk add xrdp xrdp-openrc"),
            vec!["xrdp", "xrdp-openrc"]
        );
        assert_eq!(
            requested_packages("sudo pacman -S --needed extra/xfce4"),
            vec!["xfce4"]
        );
        assert_eq!(
            requested_packages("sudo apt-get remove -y xrdp"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn component_removal_includes_only_owned_installed_non_shared_companions() {
        let candidates = vec!["xrdp".into(), "xorgxrdp".into(), "dbus-x11".into()];
        let owned = vec![
            InstalledPackage { name: "xorgxrdp".into(), version: "1".into() },
            InstalledPackage { name: "dbus-x11".into(), version: "1".into() },
        ];
        let installed = owned.clone();
        assert_eq!(
            select_owned_companions(&candidates, Some("xrdp"), &owned, &installed),
            ["xorgxrdp"]
        );
        assert!(select_owned_companions(&candidates, Some("xrdp"), &owned, &[]).is_empty());
    }

    #[test]
    fn apk_ownership_tracks_only_new_packages_for_the_installing_component() {
        let candidates = vec!["xrdp".into()];
        let components = vec![
            ComponentPackages {
                component: "rdp".into(),
                packages: vec![
                    InstalledPackage { name: "xrdp".into(), version: "1".into() },
                    InstalledPackage { name: "libx11".into(), version: "1".into() },
                    InstalledPackage { name: "rdp-dependency".into(), version: "1".into() },
                ],
            },
            ComponentPackages {
                component: "desktop".into(),
                packages: vec![
                    InstalledPackage { name: "libx11".into(), version: "1".into() },
                ],
            },
        ];
        let mut candidates = candidates;
        append_apk_component_candidates(&mut candidates, &components, "rdp");
        assert_eq!(candidates, ["xrdp", "rdp-dependency"]);
        assert_eq!(
            new_packages(
                &[InstalledPackage { name: "base".into(), version: "1".into() }],
                &[
                    InstalledPackage { name: "base".into(), version: "1".into() },
                    InstalledPackage { name: "xrdp".into(), version: "1".into() },
                    InstalledPackage { name: "libx11".into(), version: "1".into() },
                ],
                &["xrdp".into()],
                true,
            )
            .iter()
            .map(|package| package.name.as_str())
            .collect::<Vec<_>>(),
            ["xrdp", "libx11"]
        );
    }

    #[test]
    fn older_ownership_records_default_to_no_component_scopes() {
        let file: OwnershipFile = serde_json::from_str(
            r#"{"version":1,"hosts":[{"host_id":"id","host":"host","ssh_port":22,"ssh_user":"user","os_id":"alpine","os_version":"3.24","packages":[]}]}"#,
        )
        .unwrap();
        assert!(file.hosts[0].components.is_empty());
    }

    #[test]
    fn verified_component_removal_drops_its_scope_but_keeps_other_owners() {
        let mut components = vec![
            ComponentPackages {
                component: "rdp".into(),
                packages: vec![InstalledPackage { name: "libx11".into(), version: "1".into() }],
            },
            ComponentPackages {
                component: "desktop".into(),
                packages: vec![InstalledPackage { name: "libx11".into(), version: "1".into() }],
            },
        ];
        assert_eq!(remove_component_packages(&mut components, "rdp"), 1);
        assert_eq!(components.len(), 1);
        assert_eq!(components[0].component, "desktop");
        assert_eq!(remove_component_packages(&mut components, "rdp"), 0);
    }

    #[test]
    fn owned_companions_are_appended_only_to_package_removal_steps() {
        let mut plan = super::super::plan::ActionPlan {
            summary: "Uninstall xrdp",
            steps: vec![
                super::super::plan::ActionStep {
                    id: "rpm-removal-check", title: "Check", command: "sudo rpm -e --test xrdp".into(),
                    effect: "Check", needs_root: true, undo_note: "No change",
                },
                super::super::plan::ActionStep {
                    id: "stop", title: "Stop", command: "sudo systemctl stop xrdp.service".into(),
                    effect: "Stop", needs_root: true, undo_note: "Start again",
                },
                super::super::plan::ActionStep {
                    id: "uninstall", title: "Remove", command: "sudo rpm -e xrdp".into(),
                    effect: "Remove", needs_root: true, undo_note: "Reinstall",
                },
            ],
            warnings: Vec::new(),
        };
        append_owned_removal_packages(&mut plan, &["xorgxrdp".into(), "bad;token".into()]);
        assert_eq!(plan.steps[0].command, "sudo rpm -e --test xrdp xorgxrdp");
        assert_eq!(plan.steps[1].command, "sudo systemctl stop xrdp.service");
        assert_eq!(plan.steps[2].command, "sudo rpm -e xrdp xorgxrdp");
    }

    #[test]
    fn untracked_removal_requires_explicit_choice() {
        assert!(uninstall_notice("xrdp", Ok(false))
            .contains("continue only if you choose to remove this package"));
        assert!(
            uninstall_notice("xrdp", Ok(true)).contains("recorded as installed by Server Launcher")
        );
    }

    #[test]
    fn ownership_is_cleared_only_for_packages_absent_from_the_scan() {
        let mut owned = vec![
            InstalledPackage {
                name: "xrdp".into(),
                version: "1".into(),
            },
            InstalledPackage {
                name: "xorgxrdp".into(),
                version: "1".into(),
            },
        ];
        let installed = vec![InstalledPackage {
            name: "xorgxrdp".into(),
            version: "1".into(),
        }];
        assert_eq!(forget_packages(&mut owned, &installed), 1);
        assert_eq!(
            owned
                .iter()
                .map(|package| package.name.as_str())
                .collect::<Vec<_>>(),
            ["xorgxrdp"]
        );
    }
}
