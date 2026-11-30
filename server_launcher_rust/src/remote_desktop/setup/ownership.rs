use super::model::{InstalledPackage, ServiceInventoryReport};
use crate::config::SshRemoteHost;
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, sync::Mutex};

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
}

pub(crate) fn record_install(
    host: &SshRemoteHost,
    before: &ServiceInventoryReport,
    after: &ServiceInventoryReport,
    requested: &[String],
) -> Result<usize, String> {
    if before.package_scan_complete != Some(true)
        || after.package_scan_complete != Some(true)
        || before.os_id != after.os_id
        || before.os_version != after.os_version
    {
        return Err("Package ownership could not be verified because complete scans of the same OS release are unavailable.".into());
    }
    let mut newly_installed = after
        .installed_packages
        .iter()
        .filter(|package| requested.iter().any(|name| name == &package.name))
        .filter(|package| {
            !before
                .installed_packages
                .iter()
                .any(|old| old.name == package.name)
        })
        .cloned()
        .collect::<Vec<_>>();
    if newly_installed.is_empty() {
        return Ok(0);
    }
    let newly_installed_count = newly_installed.len();
    if newly_installed.len() > 32 {
        return Err("The package ownership result exceeded its safety limit.".into());
    }
    let directory = super::history::state_directory()?;
    let path = directory.join("remote-service-package-ownership.json");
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
        });
        ownership.hosts.len() - 1
    });
    let record = &mut ownership.hosts[index];
    record.os_id = before.os_id.clone().unwrap_or_default();
    record.os_version = before.os_version.clone().unwrap_or_default();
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
    while ownership
        .hosts
        .iter()
        .map(|entry| entry.packages.len())
        .sum::<usize>()
        > 512
    {
        let Some(first) = ownership.hosts.first_mut() else {
            break;
        };
        if first.packages.is_empty() {
            ownership.hosts.remove(0);
        } else {
            first.packages.remove(0);
        }
    }
    fs::create_dir_all(&directory)
        .map_err(|error| format!("Could not create package ownership folder: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))
            .map_err(|error| format!("Could not protect package ownership folder: {error}"))?;
    }
    let mut temporary = tempfile::NamedTempFile::new_in(&directory)
        .map_err(|error| format!("Could not stage package ownership data: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temporary
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("Could not protect package ownership data: {error}"))?;
    }
    let contents = serde_json::to_vec(&ownership)
        .map_err(|error| format!("Could not encode package ownership data: {error}"))?;
    if contents.len() as u64 > MAX_FILE_BYTES {
        return Err("Local package ownership data reached its safety limit.".into());
    }
    temporary
        .write_all(&contents)
        .and_then(|()| temporary.as_file().sync_all())
        .map_err(|error| format!("Could not write package ownership data: {error}"))?;
    temporary
        .persist(&path)
        .map_err(|error| format!("Could not replace package ownership data: {}", error.error))?;
    Ok(newly_installed_count)
}

pub(crate) fn requested_packages(command: &str) -> Vec<String> {
    let mut after_install = false;
    command
        .split_ascii_whitespace()
        .filter_map(|token| {
            if !after_install && matches!(token, "install" | "add" | "-S") {
                after_install = true;
                return None;
            }
            (after_install
                && matches!(
                    token,
                    "xrdp"
                        | "xorgxrdp"
                        | "xrdp-selinux"
                        | "tigervnc"
                        | "tigervnc-standalone-server"
                        | "tigervnc-tools"
                        | "tigervnc-server"
                        | "tigervnc-x11-server"
                        | "tigervnc-openrc"
                        | "xorg-x11-Xvnc"
                        | "dbus-x11"
                ))
            .then(|| token.to_owned())
        })
        .collect()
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
            requested_packages("sudo apt-get remove -y xrdp"),
            Vec::<String>::new()
        );
    }
}
