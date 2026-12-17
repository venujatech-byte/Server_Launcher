#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "banner from ssh\nSLD/1\tbegin\nSLD/1\tfield\thost\tos_id\tubuntu\nSLD/1\tfield\thost\tinit\tsystemd\nSLD/1\tfield\thost\tuser\troot\nSLD/1\tfield\thost\txrdp_sesman_unit_present\t0\nSLD/1\tfield\thost\txrdp_sesman_unit_active\t0\nSLD/1\tfield\thost\txrdp_sesman_unit_enabled\t0\nSLD/1\tfield\trdp\tinstalled\t1\nSLD/1\tfield\trdp\tunit_active\t1\nSLD/1\tfield\trdp\tunit_enabled\t1\nSLD/1\tlistener\trdp\t0.0.0.0\t3389\t-\t-\t-\nSLD/1\tfield\tvnc\tinstalled\t1\nSLD/1\tfield\tvnc\tmanual_process\t1\nSLD/1\tlistener\tvnc\t0.0.0.0\t5901\tXtigervnc\t26146\tubuntu\nSLD/1\tdisplay\tvnc\t:1\t5901\tubuntu\nSLD/1\tend\n";

    #[test]
    fn parses_resource_capacity_when_reported() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\tavailable_memory_mb\t329\n",
            "SLD/1\tfield\thost\ttotal_memory_mb\t2560\n",
            "SLD/1\tfield\thost\tfree_disk_mb\t12280\n",
            "SLD/1\tfield\thost\ttotal_disk_mb\t21924\n",
            "SLD/1\tend\n",
        )).unwrap();
        assert_eq!(report.available_memory_mb, Some(329));
        assert_eq!(report.total_memory_mb, Some(2560));
        assert_eq!(report.free_disk_mb, Some(12280));
        assert_eq!(report.total_disk_mb, Some(21924));
    }

    #[test]
    fn parses_rdp_without_process_and_manual_vnc_on_display_one_port() {
        let report = parse_inventory(SAMPLE).unwrap();
        assert_eq!(report.os_id.as_deref(), Some("ubuntu"));
        assert_eq!(report.init_system, Some(InitSystem::Systemd));
        assert_eq!(report.rdp.listeners[0].port, 3389);
        assert_eq!(report.rdp.unit_enabled, Some(true));
        assert_eq!(report.xrdp_sesman_unit_present, Some(false));
        assert_eq!(report.xrdp_sesman_unit_active, Some(false));
        assert_eq!(report.xrdp_sesman_unit_enabled, Some(false));
        assert_eq!(report.rdp.listeners[0].process, None);
        assert_eq!(report.vnc.listeners[0].port, 5901);
        assert_eq!(report.vnc.listeners[0].process.as_deref(), Some("Xtigervnc"));
        assert_eq!(report.vnc.manual_process, Some(true));
        assert_eq!(report.vnc.displays[0].display, ":1");
        assert_eq!(report.vnc.displays[0].port, 5901);
    }

    #[test]
    fn parses_cache_only_rpm_package_availability_evidence() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\trpm_rdp_package_query_complete\t1\n",
            "SLD/1\tfield\thost\trpm_rdp_available_package\txrdp\n",
            "SLD/1\tfield\thost\trpm_rdp_available_package\txorgxrdp\n",
            "SLD/1\tfield\thost\trpm_rdp_available_package\txrdp-selinux\n",
            "SLD/1\tfield\thost\trpm_rdp_available_package\tpulseaudio-module-xrdp\n",
            "SLD/1\tend\n",
        ))
        .unwrap();
        assert_eq!(report.rpm_rdp_package_query_complete, Some(true));
        assert_eq!(
            report.rpm_rdp_available_packages,
            ["xrdp", "xorgxrdp", "xrdp-selinux", "pulseaudio-module-xrdp"]
        );
    }

    #[test]
    fn parses_cache_only_rpm_vnc_package_availability_evidence() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\trpm_vnc_package_query_complete\t1\n",
            "SLD/1\tfield\thost\trpm_vnc_available_package\ttigervnc-server\n",
            "SLD/1\tfield\thost\trpm_vnc_available_package\ttigervnc-x11-server\n",
            "SLD/1\tend\n",
        ))
        .unwrap();
        assert_eq!(report.rpm_vnc_package_query_complete, Some(true));
        assert_eq!(report.rpm_vnc_available_packages, ["tigervnc-server", "tigervnc-x11-server"]);
    }

    #[test]
    fn parses_rpm_audio_module_scan_evidence() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\txrdp_audio_installed\t1\n",
            "SLD/1\tfield\thost\txrdp_audio_package\tpipewire-module-xrdp\n",
            "SLD/1\tfield\thost\txrdp_audio_files_present\t1\n",
            "SLD/1\tfield\thost\txrdp_audio_removed\tpulseaudio-module-xrdp\n",
            "SLD/1\tend\n",
        ))
        .unwrap();
        assert_eq!(report.xrdp_audio_installed, Some(true));
        assert_eq!(report.xrdp_audio_package.as_deref(), Some("pipewire-module-xrdp"));
        assert_eq!(report.xrdp_audio_files_present, Some(true));
        assert_eq!(report.xrdp_audio_removed, ["pulseaudio-module-xrdp"]);
    }

    #[test]
    fn accepts_xclip_in_vnc_setup_inventory() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\tpackage_scan_complete\t1\n",
            "SLD/1\tfield\thost\tinstalled_package\txclip@0.13-3\n",
            "SLD/1\tfield\tvnc\tlistener_scan_complete\t1\n",
            "SLD/1\tend\n",
        ))
        .unwrap();
        assert_eq!(report.package_scan_complete, Some(true));
        assert!(report.vnc.listener_scan_complete);
        assert_eq!(report.installed_packages[0].name, "xclip");
        assert_eq!(report.installed_packages[0].version, "0.13-3");
    }

    #[test]
    fn partial_display_scan_keeps_fields_around_bad_records() {
        let input = concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\tos_id\tubuntu\n",
            "SLD/1\tfield\thost\tinstalled_package\tunknown-package@1.0\n",
            "SLD/1\tfield\tvnc\tinstalled\t0\n",
            "SLD/1\tfield\tvnc\tlistener_scan_complete\t1\n",
        );
        assert!(parse_inventory(input).is_err());
        let report = parse_inventory_for_display(input).unwrap();
        assert_eq!(report.os_id.as_deref(), Some("ubuntu"));
        assert_eq!(report.vnc.installed, Some(false));
        assert!(report.scan_issue.is_some());
        assert!(!report.vnc.listener_scan_complete);
    }

    #[test]
    fn accepts_remaining_desktop_packages_and_tigervnc_minimal_inventory() {
        let mut inventory = String::from("SLD/1\tbegin\n");
        for name in XFCE_REMOVAL_PACKAGES.iter().copied().chain(["tigervnc-server-minimal"]) {
            inventory.push_str(&format!("SLD/1\tfield\thost\tinstalled_package\t{name}@1.0\n"));
        }
        inventory.push_str("SLD/1\tfield\trdp\tinstalled\t0\nSLD/1\tfield\tvnc\tinstalled\t0\nSLD/1\tend\n");
        let report = parse_inventory(&inventory).unwrap();
        assert_eq!(report.installed_packages.len(), XFCE_REMOVAL_PACKAGES.len() + 1);
        assert_eq!(report.rdp.installed, Some(false));
        assert_eq!(report.vnc.installed, Some(false));
    }

    #[test]
    fn parses_package_inventory_used_for_ownership_tracking() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\tpackage_scan_complete\t1\n",
            "SLD/1\tfield\thost\tinstalled_package\txrdp-openrc@0.10.4-r0\n",
            "SLD/1\tfield\thost\tinstalled_package\txfce4@4.20.0\n",
            "SLD/1\tfield\thost\tinstalled_package\tdbus-x11@1.16.2\n",
            "SLD/1\tfield\thost\tinstalled_package\tpipewire-module-xrdp@0.4.0\n",
            "SLD/1\tend\n",
        ))
        .unwrap();
        assert_eq!(report.package_scan_complete, Some(true));
        assert_eq!(
            report.installed_packages,
            [
                InstalledPackage { name: "xrdp-openrc".into(), version: "0.10.4-r0".into() },
                InstalledPackage { name: "xfce4".into(), version: "4.20.0".into() },
                InstalledPackage { name: "dbus-x11".into(), version: "1.16.2".into() },
                InstalledPackage { name: "pipewire-module-xrdp".into(), version: "0.4.0".into() },
            ]
        );
    }

    #[test]
    fn ignores_noise_and_unknown_fields_but_rejects_invalid_known_data() {
        let report = parse_inventory("motd\nSLD/1\tbegin\nSLD/1\tfield\thost\tnew_key\tvalue\nSLD/1\tend\n").unwrap();
        assert_eq!(report.os_id, None);
        assert!(parse_inventory("SLD/1\tbegin\nSLD/1\tfield\trdp\tinstalled\tmaybe\nSLD/1\tend\n").is_err());
        assert!(parse_inventory("SLD/1\tbegin\nSLD/1\tlistener\trdp\t*\t0\t-\t-\t-\nSLD/1\tend\n").is_err());
        assert!(parse_inventory("SLD/1\tbegin\nSLD/2\tfield\thost\tos_id\tubuntu\nSLD/1\tend\n").is_err());
    }

    #[test]
    fn percent_decodes_listener_owner_and_rejects_bad_escapes() {
        let report = parse_inventory("SLD/1\tbegin\nSLD/1\tlistener\tvnc\t127.0.0.1\t5901\tXtigervnc\t1\tuser%20name\nSLD/1\tend\n").unwrap();
        assert_eq!(report.vnc.listeners[0].owner.as_deref(), Some("user name"));
        assert!(parse_inventory("SLD/1\tbegin\nSLD/1\tfield\thost\tuser\tbad%XZ\nSLD/1\tend\n").is_err());
    }

    #[test]
    fn rejects_oversized_report_and_duplicate_singleton() {
        assert!(parse_inventory(&"x".repeat(MAX_REPORT_BYTES + 1)).is_err());
        assert!(parse_inventory("SLD/1\tbegin\nSLD/1\tfield\thost\tos_id\tubuntu\nSLD/1\tfield\thost\tos_id\tfedora\nSLD/1\tend\n").is_err());
    }

    #[test]
    fn derives_readiness_and_exposure_without_confusing_process_with_handshake() {
        let report = parse_inventory(SAMPLE).unwrap();
        assert_eq!(report.rdp.state(), ServiceState::RunningSystemd);
        assert_eq!(report.rdp.exposure(), Exposure::AllInterfaces);
        assert_eq!(report.vnc.state(), ServiceState::RunningManual);
        assert_eq!(report.vnc.exposure(), Exposure::AllInterfaces);
        assert_eq!(ServiceInventory::default().state(), ServiceState::Unknown);
        assert_eq!(ServiceInventory::default().exposure(), Exposure::Unknown);
        let ambiguous = ServiceInventory {
            installed: Some(true),
            unit_active: Some(false),
            listeners: report.rdp.listeners.clone(),
            ..Default::default()
        };
        assert_eq!(ambiguous.state(), ServiceState::Unknown);
    }

    #[test]
    fn derives_each_service_readiness_from_scan_and_handshake_evidence() {
        use super::Readiness;

        let mut report = ServiceInventoryReport {
            os_id: Some("ubuntu".into()),
            init_system: Some(InitSystem::Systemd),
            ..Default::default()
        };
        report.rdp.installed = Some(false);
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::NotInstalled);

        report.rdp.installed = Some(true);
        report.rdp.unit_present = Some(true);
        report.rdp.unit_active = Some(false);
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::InstalledStopped);

        report.rdp.unit_failed = Some(true);
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::Failed);

        report.rdp.unit_failed = Some(false);
        report.rdp.unit_active = Some(true);
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::RunningSystemd);

        report.rdp.unit_active = Some(false);
        report.rdp.manual_process = Some(true);
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::RunningManual);

        report.rdp_handshake = Some(Err("Connection timed out".into()));
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::RunningNotReachable);
        report.rdp_handshake = Some(Ok("X.224 negotiation succeeded".into()));
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::Ready);

        report.rdp.manual_process = None;
        report.rdp.installed = None;
        report.rdp.unit_present = None;
        report.rdp_handshake = Some(Ok("X.224 negotiation succeeded".into()));
        assert_eq!(
            report.readiness(DesktopProtocol::Rdp),
            Readiness::HandshakeSucceededUnconfirmed
        );

        report.rdp_handshake = Some(Err("Connection refused".into()));
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::NotReachable);

        report.rdp_handshake = None;
        report.init_system = Some(InitSystem::Unknown);
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::LimitedDetection);

        report.init_system = Some(InitSystem::Systemd);
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::Unknown);
        assert_eq!(
            ServiceInventoryReport::default().readiness(DesktopProtocol::Rdp),
            Readiness::LimitedDetection
        );
    }

    #[test]
    fn rejects_an_extra_non_loopback_listener() {
        let mut report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\trdp\tconfigured_loopback\t1\n",
            "SLD/1\tfield\trdp\tconfigured_port\t3389\n",
            "SLD/1\tfield\trdp\tunit_active\t1\n",
            "SLD/1\tlistener\trdp\t127.0.0.1\t3389\t-\t-\t-\n",
            "SLD/1\tfield\trdp\tlistener_scan_complete\t1\n",
            "SLD/1\tend\n",
        )).unwrap();
        assert!(report.rdp.has_configured_loopback_listener());
        report.rdp.listener_scan_complete = false;
        assert!(!report.rdp.has_configured_loopback_listener());
        report.rdp.listener_scan_complete = true;
        report.rdp.listeners[0].port = 3390;
        assert!(!report.rdp.has_configured_loopback_listener());
        report.rdp.listeners[0].port = 3389;
        let mut extra = report.rdp.listeners[0].clone();
        extra.address = "0.0.0.0".into();
        report.rdp.listeners.push(extra);
        assert!(!report.rdp.has_configured_loopback_listener());
    }

    #[test]
    fn parses_desktop_startup_file_evidence() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\trdp_session_file\t1\n",
            "SLD/1\tfield\thost\tvnc_session_file\t1\n",
            "SLD/1\tfield\thost\tvnc_xstartup_xdg\t1\n",
            "SLD/1\tfield\thost\tvnc_managed_session_config\t1\n",
            "SLD/1\tfield\thost\tvnc_display_one_mapping\tother-user\n",
            "SLD/1\tend\n",
        )).unwrap();
        assert_eq!(report.rdp_session_file, Some(true));
        assert_eq!(report.vnc_session_file, Some(true));
        assert!(report.vnc_xstartup_xdg);
        assert!(report.vnc_managed_session_config);
        assert_eq!(report.vnc_display_one_mapping, Some(VncDisplayMapping::OtherUser));
        assert!(!report.vnc_xstartup_legacy);
    }

    #[test]
    fn parses_only_known_session_ownership_marker_modes() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\trdp_session_owned\talpine-xinitrc\n",
            "SLD/1\tfield\thost\tvnc_session_owned\trpm-xdg\n",
            "SLD/1\tend\n",
        ))
        .unwrap();
        assert_eq!(report.rdp_session_owned.as_deref(), Some("alpine-xinitrc"));
        assert_eq!(report.vnc_session_owned.as_deref(), Some("rpm-xdg"));
        assert!(parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\trdp_session_owned\t../session\n",
            "SLD/1\tend\n",
        ))
        .is_err());
    }

    #[test]
    fn parses_read_only_vnc_display_readiness_statuses() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\tvnc_display_one_template_available\t1\n",
            "SLD/1\tfield\thost\tvnc_display_one_unit_present\t1\n",
            "SLD/1\tfield\thost\tvnc_display_one_unit_active\t0\n",
            "SLD/1\tfield\thost\tvnc_display_one_mapping\tssh-user\n",
            "SLD/1\tfield\thost\tvnc_password_file_status\tready\n",
            "SLD/1\tfield\thost\tvnc_localhost_config\tconfirmed\n",
            "SLD/1\tend\n",
        ))
        .unwrap();
        assert_eq!(report.vnc_display_one_template_available, Some(true));
        assert_eq!(report.vnc_display_one_unit_present, Some(true));
        assert_eq!(report.vnc_display_one_unit_active, Some(false));
        assert_eq!(report.vnc_display_one_mapping, Some(VncDisplayMapping::SshUser));
        assert_eq!(
            report.vnc_password_file_status,
            Some(VncPasswordFileStatus::Ready)
        );
        assert_eq!(
            report.vnc_localhost_config,
            Some(VncLocalhostConfig::Confirmed)
        );
    }

    #[test]
    fn parses_safe_password_and_localhost_config_states() {
        for (password, expected_password, localhost, expected_localhost) in [
            (
                "missing",
                VncPasswordFileStatus::Missing,
                "not-confirmed",
                VncLocalhostConfig::NotConfirmed,
            ),
            (
                "unsafe",
                VncPasswordFileStatus::Unsafe,
                "unknown",
                VncLocalhostConfig::Unknown,
            ),
        ] {
            let output = format!(
                "SLD/1\tbegin\nSLD/1\tfield\thost\tvnc_password_file_status\t{password}\nSLD/1\tfield\thost\tvnc_localhost_config\t{localhost}\nSLD/1\tend\n"
            );
            let report = parse_inventory(&output).unwrap();
            assert_eq!(report.vnc_password_file_status, Some(expected_password));
            assert_eq!(report.vnc_localhost_config, Some(expected_localhost));
        }
    }

    #[test]
    fn parses_missing_invalid_and_ambiguous_vnc_display_states() {
        for (value, expected) in [
            ("missing", VncDisplayMapping::Missing),
            ("invalid", VncDisplayMapping::Invalid),
            ("ambiguous", VncDisplayMapping::Ambiguous),
            ("unassigned", VncDisplayMapping::Unassigned),
            ("other-user", VncDisplayMapping::OtherUser),
        ] {
            let output = format!(
                "SLD/1\tbegin\nSLD/1\tfield\thost\tvnc_display_one_mapping\t{value}\nSLD/1\tend\n"
            );
            let report = parse_inventory(&output).unwrap();
            assert_eq!(report.vnc_display_one_mapping, Some(expected));
        }
    }

    #[test]
    fn permits_multiple_desktop_sessions_and_classifies_loopback() {
        let report = parse_inventory("SLD/1\tbegin\nSLD/1\tfield\thost\tdesktop_session\txfce\nSLD/1\tfield\thost\tdesktop_session\tgnome\nSLD/1\tlistener\trdp\t127.0.0.1\t3389\t-\t-\t-\nSLD/1\tend\n").unwrap();
        assert_eq!(report.desktop_sessions, ["xfce", "gnome"]);
        assert_eq!(report.rdp.exposure(), Exposure::LocalhostOnly);
        let unknown_listener = ServiceInventory {
            listeners: vec![Listener {
                address: "unknown".into(),
                port: 5901,
                process: None,
                pid: None,
                owner: None,
            }],
            ..Default::default()
        };
        assert_eq!(unknown_listener.exposure(), Exposure::Unknown);
    }

    #[test]
    fn parses_bind_variants_multiple_displays_and_rejects_truncated_records() {
        let report = parse_inventory("SLD/1\tbegin\nSLD/1\tfield\thost\tinit\tother\nSLD/1\tlistener\trdp\t[::]\t3389\t-\t-\t-\nSLD/1\tlistener\tvnc\t*\t5901\t-\t-\t-\nSLD/1\tlistener\tvnc\t192.0.2.10\t5902\tXtigervnc\t7\tuser\nSLD/1\tdisplay\tvnc\t:1\t5901\tuser\nSLD/1\tdisplay\tvnc\t:2\t5902\tuser\nSLD/1\tend\n").unwrap();
        assert_eq!(report.init_system, Some(InitSystem::Other));
        assert_eq!(report.rdp.exposure(), Exposure::AllInterfaces);
        assert_eq!(report.vnc.exposure(), Exposure::AllInterfaces);
        assert_eq!(report.vnc.listeners[1].address, "192.0.2.10");
        assert_eq!(report.vnc.displays.iter().map(|display| display.port).collect::<Vec<_>>(), [5901, 5902]);

        assert!(parse_inventory("SLD/1\tbegin\nSLD/1\tlistener\tvnc\t127.0.0.1\t5901\t-").is_err());
        assert!(parse_inventory("SLD/1\tbegin\nSLD/1\tlistener\tvnc\t127.0.0.1").is_err());

        let specific = ServiceInventory {
            listeners: vec![Listener {
                address: "192.0.2.10".into(),
                port: 5901,
                process: None,
                pid: None,
                owner: None,
            }],
            ..Default::default()
        };
        assert_eq!(specific.exposure(), Exposure::SpecificAddress("192.0.2.10".into()));
        let localhost = ServiceInventory {
            listeners: vec![Listener {
                address: "localhost".into(),
                port: 5901,
                process: None,
                pid: None,
                owner: None,
            }],
            ..Default::default()
        };
        assert_eq!(localhost.exposure(), Exposure::LocalhostOnly);
    }
}
