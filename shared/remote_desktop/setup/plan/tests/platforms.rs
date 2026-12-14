#[test]
fn linux_actions_require_a_listed_release() {
    let mut report = verified_ubuntu();
    for version in [None, Some("24.10")] {
        report.os_version = version.map(str::to_owned);
        for intent in [Intent::InstallAndStart, Intent::InstallAudio, Intent::Uninstall] {
            let error = build_plan(&report, DesktopProtocol::Rdp, intent).unwrap_err();
            assert!(error.contains("unsupported for automated actions"));
        }
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Start).is_err());
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Stop).is_err());
    }
}

#[test]
fn windows_service_actions_require_elevation_and_an_exact_vendor_service() {
    let mut report = verified_ubuntu();
    report.os_id = Some("windows".into());
    report.os_version = Some("20348".into());
    report.os_pretty_name = Some("Windows Server 2022 (ServerStandard)".into());
    report.rdp.connection_enabled = Some(true);
    assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Start).is_err());
    report.windows_admin = Some(true);
    for intent in [Intent::Start, Intent::Restart] {
        assert!(build_plan(&report, DesktopProtocol::Rdp, intent)
            .unwrap_err().contains("tunnel-only access"));
    }
    let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::Stop).unwrap();
    assert!(!plan.steps[0].needs_root);
    assert!(super::super::exec::command_for_step(&plan.steps[0], false, false)
        .unwrap().starts_with("powershell.exe -NoProfile"));
    for verb in ["start", "restart"] {
        let mut step = plan.steps[0].clone();
        step.command = format!("windows-service {verb} TermService").into();
        assert!(super::super::exec::command_for_step(&step, false, false).is_err());
    }
    report.vnc.installed = Some(true);
    report.vnc.windows_service = Some("tvnserver-custom".into());
    assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Start).is_err());
    report.vnc.windows_service = Some("tvnserver".into());
    assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Stop).is_ok());
    report.os_version = Some("99999".into());
    assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Stop).is_err());
}

#[test]
fn install_plan_requires_detected_apt_capability() {
    let mut report = verified_ubuntu();
    report.package_manager = Some("unknown".into());
    assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_err());

    report.package_manager = None;
    assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_err());

    report.package_manager = Some("apt".into());
    report.rdp.installed = Some(false);
    assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_ok());
}

#[test]
fn package_install_requires_a_complete_scan_and_confirmed_absence() {
    let mut report = verified_ubuntu();
    report.rdp.installed = None;
    assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_err());

    report.rdp.installed = Some(false);
    report.package_scan_complete = None;
    assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_err());

    report.package_scan_complete = Some(true);
    assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_ok());

    report.package_scan_complete = None;
    assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallDesktop).is_err());
    report.package_scan_complete = Some(true);
    assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallDesktop).is_ok());
}

#[test]
fn rpm_xrdp_install_requires_repository_evidence_and_omits_unavailable_optional_selinux() {
    let mut report = verified_ubuntu();
    report.os_id = Some("fedora".into());
    report.os_version = Some("45".into());
    report.os_pretty_name = Some("Fedora".into());
    report.package_manager = Some("dnf".into());
    report.rdp.installed = Some(false);
    assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_err());

    report.rpm_rdp_package_query_complete = Some(true);
    report.rpm_rdp_available_packages = vec!["xrdp".into(), "xorgxrdp".into()];
    let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).unwrap();
    assert_eq!(plan.steps.last().unwrap().command, "sudo dnf -y install xrdp xorgxrdp");
}

#[test]
fn builds_only_the_fixed_command_for_each_supported_service_intent() {
    for (intent, summary, command) in [
        (Intent::Start, "Start xrdp", "sudo systemctl start xrdp.service"),
        (Intent::Stop, "Stop xrdp", "sudo systemctl stop xrdp.service"),
        (
            Intent::Restart,
            "Restart xrdp",
            "sudo systemctl restart xrdp.service",
        ),
    ] {
        let plan = build_plan(&verified_ubuntu(), DesktopProtocol::Rdp, intent).unwrap();
        assert_eq!(plan.summary, summary);
        let service_step = plan.steps.iter().find(|step| step.command == command).unwrap();
        assert!(!service_step.effect.is_empty());
        assert!(service_step.needs_root);
        if intent == Intent::Stop {
            let commands: Vec<_> = plan.steps.iter().map(|step| step.command.as_ref()).collect();
            assert_eq!(commands, [
                "sudo systemctl stop xrdp.service",
                "sudo systemctl stop xrdp-sesman.service",
                "sudo setup-end-xrdp-sessions",
            ]);
        }
    }
}

#[test]
fn each_linux_package_profile_produces_fixed_reviewable_commands() {
    use DesktopProtocol::{Rdp, Vnc};
    use Intent::{InstallAndStart, Uninstall};

    for (distro, manager, protocol, install, remove) in [
        ("fedora", "dnf", Rdp, "sudo dnf -y install xrdp xorgxrdp xrdp-selinux", Some("sudo rpm -e xrdp")),
        ("fedora", "dnf", Vnc, "sudo dnf -y install tigervnc-x11-server pulseaudio-utils xclip", Some("sudo rpm -e tigervnc-x11-server")),
        ("amzn", "dnf", Vnc, "sudo dnf -y install tigervnc-server pulseaudio-utils xclip", Some("sudo rpm -e tigervnc-server")),
        ("ol", "dnf", Rdp, "sudo dnf -y install xrdp xorgxrdp xrdp-selinux", Some("sudo rpm -e xrdp")),
        ("ol", "dnf", Vnc, "sudo dnf -y install tigervnc-server pulseaudio-utils xclip", Some("sudo rpm -e tigervnc-server")),
        ("rocky", "dnf", Vnc, "sudo dnf -y install tigervnc-server pulseaudio-utils xclip", Some("sudo rpm -e tigervnc-server")),
        ("rocky", "yum", Rdp, "sudo yum -y install xrdp xorgxrdp xrdp-selinux", Some("sudo rpm -e xrdp")),
        ("opensuse-leap", "zypper", Vnc, "sudo zypper --non-interactive install --no-recommends --no-force-resolution xorg-x11-Xvnc pulseaudio-utils xclip", Some("sudo rpm -e xorg-x11-Xvnc")),
        ("arch", "pacman", Vnc, "sudo pacman -S --needed --noconfirm tigervnc libpulse xclip", Some("sudo pacman -R --noconfirm tigervnc")),
    ] {
        let mut report = ServiceInventoryReport {
            os_id: Some(distro.into()),
            os_version: match distro {
                "fedora" => Some("45".into()),
                "rocky" | "ol" => Some("9".into()),
                "amzn" => Some("2023".into()),
                "opensuse-leap" => Some("16.1".into()),
                "alpine" => Some("3.24.4".into()),
                _ => None,
            },
            enabled_extra_repositories: (distro == "ol").then(|| "ol9_developer_EPEL".into()),
            package_manager: Some(manager.into()),
            package_scan_complete: Some(true),
            ..Default::default()
        };
        if protocol == Rdp && matches!(manager, "dnf" | "yum") {
            report.rpm_rdp_package_query_complete = Some(true);
            report.rpm_rdp_available_packages = vec![
                "xrdp".into(),
                "xorgxrdp".into(),
                "xrdp-selinux".into(),
            ];
        }
        if protocol == Vnc && matches!(manager, "dnf" | "yum") {
            report.rpm_vnc_package_query_complete = Some(true);
            report.rpm_vnc_available_packages = vec![install.split_whitespace().last().unwrap().into()];
        }
        if distro == "opensuse-leap" {
            report.package_scan_complete = Some(true);
            report.installed_packages = vec![super::super::model::InstalledPackage {
                name: "xorg-x11-Xvnc".into(),
                version: "1.15.0".into(),
            }];
        }
        let stopped = super::super::model::ServiceInventory {
            installed: Some(false),
            configured_loopback: Some(true),
            unit_present: Some(false),
            manual_process: Some(false),
            listener_scan_complete: true,
            ..Default::default()
        };
        report.rdp = stopped.clone();
        report.vnc = stopped;
        for (intent, expected) in [(InstallAndStart, Some(install)), (Uninstall, remove)] {
            let installed = Some(intent != InstallAndStart);
            report.rdp.installed = installed;
            report.vnc.installed = installed;
            let actual = build_plan(&report, protocol, intent);
            if let Some(expected) = expected {
                let plan = actual.unwrap();
                if distro == "opensuse-leap" && protocol == Vnc && intent == InstallAndStart {
                    assert_eq!(plan.steps.len(), 2);
                    assert_eq!(plan.steps[0].command, "sudo zypper --non-interactive install --no-recommends --no-force-resolution --dry-run xorg-x11-Xvnc");
                } else if let Some(package) = expected.strip_prefix("sudo rpm -e ") {
                    assert_eq!(plan.steps.len(), 2);
                    assert_eq!(plan.steps[0].command, format!("sudo rpm -e --test {package}"));
                } else {
                    assert_eq!(plan.steps.len(), 1);
                }
                assert_eq!(plan.steps.last().unwrap().command, expected);
                for step in &plan.steps {
                    for (root, password) in [(true, false), (false, false), (false, true)] {
                        assert!(super::super::exec::command_for_step(step, root, password).is_ok());
                    }
                }
            } else {
                assert!(actual.is_err());
            }
        }
    }
}

#[test]
fn alpine_rdp_install_uses_registry_packages_and_only_pinned_stable_repositories() {
    let mut report = ServiceInventoryReport {
        os_id: Some("alpine".into()),
        os_version: Some("3.24.4".into()),
        package_manager: Some("apk".into()),
        init_system: Some(InitSystem::OpenRc),
        rdp: super::super::model::ServiceInventory {
            installed: Some(false),
            configured_loopback: Some(true),
            listener_scan_complete: true,
            unit_present: Some(false),
            manual_process: Some(false),
            ..Default::default()
        },
        ..Default::default()
    };
    let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).unwrap();
    assert_eq!(plan.steps.len(), 2);
    assert!(plan.steps[0].command.contains("--simulate add xrdp xrdp-openrc"));
    assert!(plan.steps[1].command.contains("add xrdp xrdp-openrc"));
    assert!(plan.steps.iter().all(|step| {
        step.command.contains("/v3.24/main")
            && step.command.contains("/v3.24/community")
            && !step.command.contains("/edge/")
    }));
    report.os_version = Some("3.25.0".into());
    assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_err());
}

#[test]
fn refuses_unverified_hosts_and_unverified_mutations() {
    let mut report = verified_ubuntu();
    report.os_id = Some("fedora".into());
    report.os_version = Some("45".into());
    assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Start).is_err());

    let mut report = verified_ubuntu();
    report.rdp.installed = Some(false);
    assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Start).is_err());
    let mut report = verified_ubuntu();
    report.rdp.unit_present = Some(false);
    assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Start).is_err());
    assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Start).is_err());

}
