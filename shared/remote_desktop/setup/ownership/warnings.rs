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
