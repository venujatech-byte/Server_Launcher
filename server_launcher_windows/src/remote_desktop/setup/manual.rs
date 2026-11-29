use super::super::credentials::DesktopProtocol;
use super::model::{InitSystem, ServiceInventoryReport};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ManualInstructions {
    pub install: Vec<String>,
    pub start: Vec<String>,
    pub verify: Vec<String>,
    pub note: String,
}

fn linux_package_profile(
    os_id: &str,
    manager: &str,
) -> Option<(Option<&'static str>, &'static str, &'static str)> {
    Some(match (os_id, manager) {
        ("ubuntu" | "debian", "apt") => {
            (Some("xrdp"), "tigervnc-standalone-server", "sudo apt-get install")
        }
        ("fedora" | "rocky" | "almalinux" | "rhel" | "centos", "dnf") => {
            (Some("xrdp"), "tigervnc-server", "sudo dnf install")
        }
        ("rocky" | "almalinux" | "rhel" | "centos", "yum") => {
            (Some("xrdp"), "tigervnc-server", "sudo yum install")
        }
        ("opensuse-tumbleweed" | "opensuse-leap" | "opensuse" | "sles", "zypper") => {
            (Some("xrdp"), "xorg-x11-Xvnc", "sudo zypper install")
        }
        ("arch", "pacman") => (None, "tigervnc", "sudo pacman -S"),
        ("alpine", "apk") => (Some("xrdp"), "tigervnc", "sudo apk add"),
        _ => return None,
    })
}

pub(crate) fn instructions(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
    port: u16,
) -> Option<ManualInstructions> {
    if port == 0 {
        return None;
    }
    if report.os_id.as_deref() == Some("windows") {
        return Some(match protocol {
            DesktopProtocol::Rdp => ManualInstructions {
                install: vec![],
                start: vec!["Start-Process ms-settings:remotedesktop".into()],
                verify: vec![
                    "Get-Service TermService".into(),
                    format!("Get-NetTCPConnection -State Listen -LocalPort {port}"),
                ],
                note: "Open Remote Desktop settings on the Windows PC and review access before enabling it. Windows Home cannot host Microsoft Remote Desktop.".into(),
            },
            DesktopProtocol::Vnc => ManualInstructions {
                install: vec![],
                start: vec![],
                verify: vec![format!("Get-NetTCPConnection -State Listen -LocalPort {port}")],
                note: "Use your VNC vendor's Windows installer and service controls. Set a password in the vendor's configuration before starting its service.".into(),
            },
        });
    }

    let Some(manager) = report.package_manager.as_deref() else {
        return Some(unsupported_linux_instructions(report));
    };
    let exact_profile = report
        .os_id
        .as_deref()
        .and_then(|os_id| linux_package_profile(os_id, manager));
    let inferred_profile = report.os_like.as_deref().and_then(|os_like| {
        os_like
            .split_ascii_whitespace()
            .find_map(|like| linux_package_profile(like, manager))
    });
    let inferred_from_os_like = exact_profile.is_none() && inferred_profile.is_some();
    let Some((rdp_package, vnc_package, install_prefix)) = exact_profile.or(inferred_profile)
    else {
        return Some(unsupported_linux_instructions(report));
    };

    let mut install = Vec::new();
    if manager == "apt" {
        install.push("sudo apt-get update".into());
    }
    if let Some(package) = match protocol {
        DesktopProtocol::Rdp => rdp_package,
        DesktopProtocol::Vnc => Some(vnc_package),
    } {
        install.push(format!("{install_prefix} {package}"));
    }

    let listener = format!("ss -ltn | grep ':{port} '");
    if protocol == DesktopProtocol::Rdp {
        let (start, status) = match (report.os_id.as_deref(), report.init_system) {
            (Some("alpine"), _) => ("sudo rc-service xrdp start", "rc-service xrdp status"),
            (_, Some(InitSystem::Systemd)) => (
                "sudo systemctl start xrdp.service",
                "systemctl status xrdp.service",
            ),
            _ => ("", ""),
        };
        let note = if inferred_from_os_like {
            "Package names are suggested from this distribution's ID_LIKE family. Confirm they exist in the configured repositories before copying. Configure a desktop backend before starting xrdp.".into()
        } else if report.os_id.as_deref() == Some("arch") {
            "Review the Arch User Repository xrdp package before installing it. Configure a desktop backend before starting xrdp.".into()
        } else {
            "Confirm xrdp is available in the configured repositories for this release. RHEL-family systems may require an administrator-approved EPEL repository. Configure a desktop backend before starting xrdp.".into()
        };
        let mut verify: Vec<String> = (!status.is_empty()).then(|| status.into()).into_iter().collect();
        verify.push(listener);
        return Some(ManualInstructions {
            install,
            start: (!start.is_empty()).then(|| start.into()).into_iter().collect(),
            verify,
            note,
        });
    }

    let display = port
        .checked_sub(5900)
        .filter(|display| (1..=99).contains(display))
        .unwrap_or(1);
    let (start, verify) = if manager == "apt" {
        (
            vec![
                "vncpasswd".into(),
                format!("vncserver :{display} -rfbport {port} -localhost yes -geometry 1920x1080 -depth 24"),
            ],
            vec!["vncserver -list".into(), listener],
        )
    } else {
        (vec![], vec![listener])
    };
    Some(ManualInstructions {
        install,
        start,
        verify,
        note: if inferred_from_os_like {
            "Package names are suggested from this distribution's ID_LIKE family. Confirm them in the configured repositories. Run vncpasswd as the intended desktop user, configure TigerVNC, and bind it to loopback.".into()
        } else {
            "Use the distribution's TigerVNC setup instructions to map a display to the intended desktop user and bind it to loopback. Run vncpasswd as that user; classic VNC passwords use at most eight bytes. The SSH tunnel is recommended.".into()
        },
    })
}

fn unsupported_linux_instructions(report: &ServiceInventoryReport) -> ManualInstructions {
    let os_name = report
        .os_pretty_name
        .as_deref()
        .or(report.os_id.as_deref())
        .unwrap_or("unknown Linux distribution");
    let os_id = report.os_id.as_deref().unwrap_or("unknown");
    let manager = report.package_manager.as_deref().unwrap_or("unknown");
    ManualInstructions {
        install: vec![],
        start: vec![],
        verify: vec![],
        note: format!(
            "No reviewed package profile is available for {os_name} (ID {os_id}, package manager {manager}). Follow this distribution's xrdp or TigerVNC documentation; the app will not guess package or service commands. Rescan after making the change."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(os: &str, manager: &str, init: InitSystem) -> ServiceInventoryReport {
        ServiceInventoryReport {
            os_id: Some(os.into()),
            package_manager: Some(manager.into()),
            init_system: Some(init),
            ..Default::default()
        }
    }

    #[test]
    fn provides_os_matched_manual_steps_and_preserves_selected_vnc_port() {
        let vnc = instructions(
            &profile("ubuntu", "apt", InitSystem::Systemd),
            DesktopProtocol::Vnc,
            5901,
        )
        .unwrap();
        assert!(vnc.install.iter().any(|command| command.contains("tigervnc-standalone-server")));
        assert!(vnc.start.iter().any(|command| command.contains("-rfbport 5901")));
        assert!(vnc.start.iter().any(|command| command.contains("-localhost yes")));
        let rdp = instructions(
            &profile("debian", "apt", InitSystem::Systemd),
            DesktopProtocol::Rdp,
            3390,
        )
        .unwrap();
        assert!(rdp.start.iter().any(|command| command.contains("xrdp.service")));
        assert!(rdp.verify.iter().any(|command| command.contains(":3390")));
    }

    #[test]
    fn selects_distro_package_and_init_instructions() {
        let alpine = instructions(
            &profile("alpine", "apk", InitSystem::Other),
            DesktopProtocol::Rdp,
            3389,
        )
        .unwrap();
        assert_eq!(alpine.install, ["sudo apk add xrdp"]);
        assert_eq!(alpine.start, ["sudo rc-service xrdp start"]);

        let fedora = instructions(
            &profile("fedora", "dnf", InitSystem::Systemd),
            DesktopProtocol::Vnc,
            5901,
        )
        .unwrap();
        assert_eq!(fedora.install, ["sudo dnf install tigervnc-server"]);
        assert!(fedora.note.contains("vncpasswd"));
        assert!(fedora.verify.iter().any(|command| command.contains(":5901")));

        let arch = instructions(
            &profile("arch", "pacman", InitSystem::Systemd),
            DesktopProtocol::Rdp,
            3389,
        )
        .unwrap();
        assert!(arch.install.is_empty());
        assert!(arch.note.contains("Arch User Repository"));
    }

    #[test]
    fn gives_safe_family_hints_and_unknown_os_instructions() {
        let mut derivative = profile("linuxmint", "apt", InitSystem::Systemd);
        derivative.os_like = Some("ubuntu debian".into());
        let hint = instructions(&derivative, DesktopProtocol::Rdp, 3389).unwrap();
        assert!(hint.install.iter().any(|command| command.contains("install xrdp")));
        assert!(hint.note.contains("ID_LIKE"));

        let unsupported = instructions(
            &profile("gentoo", "unknown", InitSystem::Other),
            DesktopProtocol::Rdp,
            3389,
        )
        .unwrap();
        assert!(unsupported.install.is_empty());
        assert!(unsupported.note.contains("gentoo"));
        assert!(instructions(&profile("ubuntu", "apt", InitSystem::Systemd), DesktopProtocol::Vnc, 0).is_none());

        let mut windows = profile("windows", "unknown", InitSystem::Unknown);
        windows.os_pretty_name = Some("Windows Home".into());
        let windows = instructions(&windows, DesktopProtocol::Rdp, 3389).unwrap();
        assert!(windows.note.contains("Windows Home"));
        assert!(windows.note.contains("Home cannot host"));
        assert!(windows.verify.iter().any(|command| command.contains("TermService")));
    }
}
