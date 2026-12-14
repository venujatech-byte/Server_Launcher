use super::model::{InstalledPackage, ServiceInventoryReport, XFCE_REMOVAL_PACKAGES};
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

include!("ownership/packages.rs");
include!("ownership/warnings.rs");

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

include!("ownership/tests.rs");
