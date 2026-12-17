fn legacy_instructions(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
    port: u16,
) -> Option<ManualInstructions> {
    if port == 0 {
        return None;
    }
    let os_id = report.os_id.as_deref();
    if unsupported_enterprise_linux(report) {
        return Some(ManualInstructions {
            install: vec![],
            uninstall: vec![],
            start: vec![],
            verify: vec![],
            note: "Unsupported version for the xrdp and TigerVNC installer. Consult your distribution's GNOME Remote Desktop (RDP) documentation.".into(),
        });
    }
    if os_id == Some("windows") {
        let mut verify_openssh = vec![
            "Get-WindowsCapability -Online -Name OpenSSH.Server* | Select-Object Name, State"
                .into(),
            "Get-Service sshd -ErrorAction SilentlyContinue".into(),
        ];
        return Some(match protocol {
            DesktopProtocol::Rdp => ManualInstructions {
                install: vec![],
                uninstall: vec![],
                start: vec!["Start-Process ms-settings:remotedesktop".into()],
                verify: {
                    verify_openssh.extend([
                    "Get-Service TermService".into(),
                    r#"Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server\WinStations\RDP-Tcp' -Name UserAuthentication"#.into(),
                    format!("Get-NetTCPConnection -State Listen -LocalPort {port}"),
                    ]);
                    verify_openssh
                },
                note: "Setup requires OpenSSH Server (sshd) installed, running and reachable before it can scan this host. From an administrator PowerShell console, if the OpenSSH Server capability is absent, review and install it with Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0, then run Set-Service sshd -StartupType Automatic and Start-Service sshd. Verify Get-Service sshd and the SSH listener before reconnecting. Windows may create a firewall rule during capability installation. Review it under existing firewall policy. Server Launcher does not change firewall rules. Before enabling or starting Remote Desktop in Windows Settings, have an administrator confirm that effective firewall and network policy block direct RDP access and that the SSH tunnel can reach loopback. Leave RDP disabled if tunnel-only access cannot be established. Rescan after enabling. Keep Network Level Authentication enabled. Group Policy can override local settings. Windows Home cannot host Microsoft Remote Desktop.".into(),
            },
            DesktopProtocol::Vnc => ManualInstructions {
                install: vec![],
                uninstall: vec![],
                start: vec![],
                verify: {
                    verify_openssh.push(
                        "Get-Service -Name tvnserver,uvnc_service,vncserver,winvnc,TigerVNC -ErrorAction SilentlyContinue"
                            .into(),
                    );
                    verify_openssh.push(format!("Get-NetTCPConnection -State Listen -LocalPort {port}"));
                    verify_openssh
                },
                note: "Setup requires OpenSSH Server (sshd) installed, running and reachable before it can scan this host. From an administrator PowerShell console, if the OpenSSH Server capability is absent, review and install it with Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0, then run Set-Service sshd -StartupType Automatic and Start-Service sshd. Verify Get-Service sshd and the SSH listener before reconnecting. Windows may create a firewall rule during capability installation. Review it under existing firewall policy. Server Launcher does not change firewall rules. Install VNC only from its vendor's official source; verify the publisher signature before running the installer. Configure a unique VNC password and loopback-only listening where the server supports it, then use the SSH tunnel. Confirm the service and listener with the verification commands. To remove it, stop the identified service from Server Launcher, then use that vendor's documented uninstaller and rescan. Server Launcher does not automate third-party VNC installation or removal.".into(),
            },
        });
    }
    let Some(manager) = report.package_manager.as_deref() else {
        return Some(unsupported_linux_instructions(report));
    };
    let exact_profile = linux_packages(report);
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
    if let Some(packages) = (protocol == DesktopProtocol::Rdp)
        .then(|| super::registry::rpm_rdp_install_packages(report))
        .flatten()
    {
        install.push(format!("{install_prefix} {packages}"));
    } else if let Some(packages) = super::registry::apt_server_packages(report, protocol) {
        install.push(format!(
            "sudo apt-get --no-remove install {}",
            packages.join(" ")
        ));
    } else if let Some(package) = match protocol {
        DesktopProtocol::Rdp => rdp_package,
        DesktopProtocol::Vnc => Some(vnc_package),
    } {
        install.push(format!("{install_prefix} {package}"));
    }
    if protocol == DesktopProtocol::Vnc && manager != "apt" {
        let audio = if manager == "pacman" { "libpulse" } else { "pulseaudio-utils" };
        install.push(format!("{install_prefix} {audio}"));
    }
    let listener = format!("ss -ltn | grep ':{port} '");
    if manager != "apt" {
        return Some(match protocol {
            DesktopProtocol::Rdp => {
                let (start, status) = match report.init_system {
                    Some(InitSystem::Systemd) => (
                        "sudo systemctl start xrdp.service",
                        "systemctl status xrdp.service",
                    ),
                    Some(InitSystem::OpenRc) => {
                        ("sudo rc-service xrdp start", "rc-service xrdp status")
                    }
                    _ => ("", ""),
                };
                ManualInstructions {
                    install,
                    uninstall: vec![],
                    start: (!start.is_empty())
                        .then(|| start.into())
                        .into_iter()
                        .collect(),
                    verify: (!status.is_empty())
                        .then(|| status.into())
                        .into_iter()
                        .chain([listener])
                        .collect(),
                    note: if rpm_rdp_packages(report).is_some()
                        && super::registry::rpm_rdp_install_packages(report).is_none()
                    {
                        "Setup could not confirm the XRDP packages in the local DNF/YUM cache. Refresh package metadata and scan again; for manual installation, check xrdp, xorgxrdp and xrdp-selinux availability before installing. Configure a desktop backend before starting xrdp.".into()
                    } else if inferred_from_os_like {
                        "Package names are suggested from this distribution's ID_LIKE family. Confirm they exist in the configured repositories before copying. Configure a desktop backend before starting xrdp.".into()
                    } else if os_id == Some("arch") {
                        "Review the Arch User Repository xrdp package before installing it. Configure a desktop backend before starting xrdp.".into()
                    } else {
                        "Confirm xrdp is available in the repositories configured for this release. RHEL-family systems may require an administrator-approved EPEL repository. Configure a desktop backend before starting xrdp.".into()
                    },
                }
            }
            DesktopProtocol::Vnc => ManualInstructions {
                install,
                uninstall: vec![],
                start: (manager != "zypper")
                    .then(|| "vncpasswd".into())
                    .into_iter()
                    .collect(),
                verify: vec![listener],
                note: if inferred_from_os_like {
                    "Package names are suggested from this distribution's ID_LIKE family. Confirm they exist in the configured repositories before copying. Configure TigerVNC for the intended desktop user and bind it to loopback.".into()
                } else {
                    "Use the distribution's TigerVNC setup instructions to map a display to the intended desktop user and bind it to loopback. Set the password as that user. If ss is unavailable, use the Service Manager scan to check the listener.".into()
                },
            },
        });
    }

    Some(match protocol {
        DesktopProtocol::Rdp => ManualInstructions {
            install,
            uninstall: vec![],
            start: vec!["sudo systemctl start xrdp.service".into()],
            verify: vec![
                "systemctl status xrdp.service --no-pager".into(),
                format!("ss -ltn | grep ':{port}'"),
            ],
            note: if inferred_from_os_like {
                "Package names are suggested from this distribution's ID_LIKE family. Confirm they exist in the configured repositories before copying. A graphical desktop session is required.".into()
            } else {
                "A graphical desktop session is required. xrdp uses its configured port (normally 3389); review your installed xrdp.ini before changing a custom port. The app will not change firewall or cloud security rules.".into()
            },
        },
        DesktopProtocol::Vnc => {
            let display = port
                .checked_sub(5900)
                .filter(|display| (1..=99).contains(display))
                .unwrap_or(1);
            ManualInstructions {
                install,
                uninstall: vec![],
                start: vec![
                    "vncpasswd".into(),
                    format!("vncserver :{display} -rfbport {port} -localhost yes -geometry 1920x1080 -depth 24"),
                ],
                verify: vec![
                    "vncserver -list".into(),
                    format!("ss -ltn | grep ':{port}'"),
                ],
                note: if inferred_from_os_like {
                    "Package names are suggested from this distribution's ID_LIKE family. Confirm they exist in the configured repositories before copying. Run as the intended desktop user, not root, and bind the server to loopback.".into()
                } else {
                    "Run as the intended desktop user, not root. Classic VNC passwords use at most eight bytes. The SSH tunnel is recommended; this server is bound to localhost. A desktop startup script may be needed for a usable session.".into()
                },
            }
        }
    })
}

fn unsupported_linux_instructions(report: &ServiceInventoryReport) -> ManualInstructions {
    let os_name = report
        .os_pretty_name
        .as_deref()
        .or(report.os_id.as_deref())
        .unwrap_or("unknown Linux distribution");
    let os_id = report.os_id.as_deref().unwrap_or("unknown");
    let package_manager = report.package_manager.as_deref().unwrap_or("unknown");
    let note = super::registry::manual_note(report)
        .map(|note| format!("{note} No reviewed automatic package profile is available for this release.",))
        .unwrap_or_else(|| format!(
            "No reviewed package profile is available for {os_name} (ID {os_id}, package manager {package_manager}). Follow this distribution's xrdp or TigerVNC documentation; the app will not guess package or service commands. Rescan after making the change."
        ));
    ManualInstructions {
        install: Vec::new(),
        uninstall: Vec::new(),
        start: Vec::new(),
        verify: Vec::new(),
        note,
    }
}
