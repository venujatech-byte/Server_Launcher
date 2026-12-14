#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_tigervnc_suggests_setting_a_missing_password() {
        use super::super::setup::model::{InitSystem, ServiceInventoryReport, VncPasswordFileStatus};

        let mut report = ServiceInventoryReport {
            os_id: Some("ubuntu".into()),
            os_version: Some("24.04".into()),
            package_manager: Some("apt".into()),
            init_system: Some(InitSystem::Systemd),
            uid: Some(1000),
            vnc_session_file: Some(true),
            vnc_password_file_status: Some(VncPasswordFileStatus::Missing),
            ..Default::default()
        };
        assert_eq!(tiger_vnc_setup_step(&report), None);
        report.vnc.installed = Some(true);
        assert_eq!(
            tiger_vnc_setup_step(&report).map(|(_, intent)| intent),
            Some(Intent::SetVncPassword)
        );
        report.vnc_display_one_unit_active = Some(true);
        assert_eq!(tiger_vnc_setup_step(&report), None);
    }

    #[test]
    fn missing_components_keep_a_manual_install_route_but_unknown_states_do_not() {
        let mut report = crate::remote_desktop::setup::model::ServiceInventoryReport::default();
        report.rdp.installed = Some(false);
        assert!(setup_install_missing(
            &report,
            DesktopProtocol::Rdp,
            Intent::InstallAndStart
        ));
        report.rdp.installed = None;
        assert!(!setup_install_missing(
            &report,
            DesktopProtocol::Rdp,
            Intent::InstallAndStart
        ));

        report.rdp_session_file = Some(false);
        assert!(setup_install_missing(
            &report,
            DesktopProtocol::Rdp,
            Intent::ConfigureSession
        ));
        report.rdp_session_file = None;
        assert!(!setup_install_missing(
            &report,
            DesktopProtocol::Rdp,
            Intent::ConfigureSession
        ));
    }

    #[test]
    fn manual_uninstall_review_is_available_for_installed_or_unknown_packages() {
        let mut report = crate::remote_desktop::setup::model::ServiceInventoryReport::default();
        report.os_id = Some("alpine".into());
        report.package_scan_complete = Some(true);
        report.rdp.installed = Some(true);
        assert!(setup_manual_uninstall_available(
            &report,
            DesktopProtocol::Rdp,
            Intent::Uninstall
        ));
        report.package_scan_complete = Some(true);
        report.rdp.installed = Some(false);
        assert!(!setup_manual_uninstall_available(
            &report,
            DesktopProtocol::Rdp,
            Intent::Uninstall
        ));
    }

    #[test]
    fn service_stop_verification_requires_known_inactive_state() {
        use crate::remote_desktop::setup::model::ServiceInventory;

        assert_eq!(service_stop_verification_failure(&ServiceInventory {
            unit_active: Some(false),
            ..Default::default()
        }), None);
        assert_eq!(service_stop_verification_failure(&ServiceInventory {
            unit_active: Some(true),
            ..Default::default()
        }), Some("the service is still active"));
        assert_eq!(service_stop_verification_failure(&ServiceInventory::default()), Some("the service state is unknown"));
    }

    #[test]
    fn windows_rdp_verification_requires_service_start_mode() {
        let mut report = crate::remote_desktop::setup::model::ServiceInventoryReport {
            os_id: Some("windows".into()),
            windows_rdp_nla: Some(true),
            ..Default::default()
        };
        report.rdp.connection_enabled = Some(false);
        report.rdp.unit_active = Some(false);
        report.rdp.unit_enabled = Some(true);
        assert!(windows_rdp_disable_verification_failure(&report).is_some());
        report.rdp.unit_enabled = Some(false);
        assert_eq!(windows_rdp_disable_verification_failure(&report), None);
        report.windows_rdp_nla = Some(false);
        assert_eq!(windows_rdp_disable_verification_failure(&report), None);
    }

    #[test]
    fn vnc_session_command_keeps_loopback_and_rejects_hostile_geometry() {
        let mut dialog = VncSessionDialog {
            host: detection_host(),
            key: "host-key".into(),
            timeout: Duration::from_secs(10),
            restart: false,
            display: 1,
            resolution_idx: VNC_RESOLUTIONS.len() - 1,
            depth_idx: 0,
            custom_res: Some("1920x1080; touch /tmp/pwned".into()),
            prefill_note: false,
            owner: "user".into(),
            output: String::new(),
            result: None,
            copied: None,
            pending: None,
        };
        assert!(vnc_session_command(&dialog).is_none());
        assert!(!valid_vnc_geometry("1920x1080; id"));
        assert!(!valid_vnc_geometry("1920x1080$(id)"));
        assert!(!valid_vnc_geometry("0x1080"));
        assert!(!valid_vnc_geometry("1920x99999"));
        assert!(valid_vnc_geometry("1920x1080"));
        assert!(!valid_vnc_geometry("426x239"));
        for &(_, resolution) in &VNC_RESOLUTIONS[..VNC_RESOLUTIONS.len() - 1] {
            assert!(valid_vnc_geometry(resolution));
        }
        dialog.resolution_idx = 0;
        assert_eq!(
            vnc_session_command(&dialog).as_deref(),
            Some("vncserver :1 -localhost yes -geometry 426x240 -depth 24")
        );
        dialog.resolution_idx = VNC_RESOLUTIONS.len() - 1;

        dialog.custom_res = Some("1280x720".into());
        assert_eq!(
            vnc_session_command(&dialog).as_deref(),
            Some("vncserver :1 -localhost yes -geometry 1280x720 -depth 24")
        );
        dialog.resolution_idx = VNC_RESOLUTIONS
            .iter()
            .position(|&(_, resolution)| resolution == "1366x768")
            .expect("1366×768 must be available as a preset");
        assert_eq!(
            vnc_session_command(&dialog).as_deref(),
            Some("vncserver :1 -localhost yes -geometry 1366x768 -depth 24")
        );
        dialog.display = 0;
        assert!(vnc_session_command(&dialog).is_none());
    }

    #[test]
    fn setup_terminal_overwrites_carriage_return_progress_and_strips_ansi() {
        let mut output = String::new();
        append_setup_output(&mut output, "previous\n");
        append_setup_output(&mut output, "10%\r");
        append_setup_output(&mut output, "20%\r");
        assert_eq!(output, "previous\n20%\r");

        append_setup_output(&mut output, "\u{1b}[31mDone\u{1b}[0m\n");
        assert_eq!(output, "previous\nDone\n");
    }

    #[test]
    fn setup_terminal_caps_line_length_and_preserves_completed_lines() {
        let mut output = String::new();
        append_setup_output(&mut output, &"x".repeat(600));
        assert_eq!(output, format!("{}\n", "x".repeat(512)));
    }

    #[test]
    fn failed_actions_name_completed_steps_and_keep_cancellation_classifiable() {
        let completed = vec!["Update package index".to_owned()];
        let error =
            with_partial_progress(Err("Install xrdp failed".into()), &completed, 4).unwrap_err();
        assert!(error.starts_with("Partial completion (1/4"));
        assert!(error.contains("Update package index"));
        assert!(error.contains("Install xrdp failed"));

        let cancelled = with_partial_progress(
            Err("Cancelled after 1 completed step(s).".into()),
            &completed,
            4,
        )
        .unwrap_err();
        assert!(cancelled.starts_with("Cancelled"));
        assert!(cancelled.contains("Update package index"));
    }

    #[test]
    fn connection_failures_get_safe_actionable_summaries() {
        assert!(probe_error_summary("TCP: connection refused on port 3389")
            .contains("No service accepted"));
        assert!(
            probe_error_summary("TCP: connection timed out on port 5901")
                .contains("may be blocking")
        );
        assert!(probe_error_summary("Handshake: unsupported security type")
            .contains("does not support"));
        assert!(probe_error_summary("DNS: could not resolve host").contains("resolved"));
        assert!(probe_error_summary("unclassified error").contains("Expand the details"));
    }

    fn detection_host() -> crate::config::SshRemoteHost {
        crate::config::SshRemoteHost {
            id: "host".into(),
            name: "Host".into(),
            host: "example.test".into(),
            port: 22,
            user: "user".into(),
            key_path: String::new(),
            password: String::new(),
            credential_ref: None,
            remote_cwd: String::new(),
            use_agent: true,
            strict_host_key: false,
            rdp: Some(crate::remote_desktop::profile::RdpProfile::default()),
            vnc: Some(crate::remote_desktop::profile::VncProfile::default()),
        }
    }

    #[test]
    fn detection_cache_key_tracks_probe_settings_without_exposing_password() {
        let host = detection_host();
        let original = detection_key(&host);
        assert_eq!(original, detection_key(&host));

        let mut changed = host.clone();
        changed.rdp.as_mut().unwrap().port += 1;
        assert_ne!(original, detection_key(&changed));

        let mut changed = host.clone();
        changed.vnc.as_mut().unwrap().tunnel_via_ssh = false;
        assert_ne!(original, detection_key(&changed));

        let mut changed = host;
        changed.password = "private-test-password".into();
        let key = detection_key(&changed);
        assert_ne!(original, key);
        assert!(!key.contains("private-test-password"));
    }

    #[test]
    fn action_port_update_waits_for_the_post_action_scan_and_is_one_shot() {
        use super::super::setup::model::{Listener, ServiceInventory, ServiceInventoryReport};

        let host = detection_host();
        let key = detection_key(&host);
        let service = ServiceInventory {
            listeners: vec![Listener {
                address: "127.0.0.1".into(),
                port: 3390,
                process: Some("xrdp".into()),
                pid: None,
                owner: None,
            }],
            ..Default::default()
        };
        let report = ServiceInventoryReport {
            rdp: service,
            ..Default::default()
        };
        let started = Instant::now();
        let mut detection = ServerDetection {
            last: Some((key.clone(), Ok(report.clone()), started)),
            action_port_update: Some((
                host.id.clone(),
                key.clone(),
                DesktopProtocol::Rdp,
                started + Duration::from_secs(1),
                None,
            )),
            ..Default::default()
        };

        assert_eq!(
            detection.take_action_port_update(&host, DesktopProtocol::Rdp),
            None
        );
        detection.last = Some((key, Ok(report), started + Duration::from_secs(2)));
        assert_eq!(
            detection.take_action_port_update(&host, DesktopProtocol::Rdp),
            Some((3390, false))
        );
        assert_eq!(
            detection.take_action_port_update(&host, DesktopProtocol::Rdp),
            None
        );
    }

    #[test]
    fn installer_port_update_uses_the_verified_endpoint_and_respects_gateway() {
        let mut host = detection_host();
        host.rdp.as_mut().unwrap().port_auto = true;
        let mut detection = ServerDetection::default();
        for gateway in ["rdg.example.invalid", ""] {
            host.rdp.as_mut().unwrap().gateway = gateway.into();
            detection.action_port_update = Some((
                host.id.clone(), detection_key(&host), DesktopProtocol::Rdp, Instant::now(), Some(3390),
            ));
            assert_eq!(
                detection.take_action_port_update(&host, DesktopProtocol::Rdp),
                gateway.is_empty().then_some((3390, true)),
            );
        }
    }

    #[test]
    fn action_port_update_does_not_replace_legacy_or_manually_edited_ports() {
        use super::super::setup::model::{Listener, ServiceInventory, ServiceInventoryReport};

        for manual in [None, Some(true)] {
            let mut host = detection_host();
            host.rdp.as_mut().unwrap().port_manual = manual;
            let key = detection_key(&host);
            let started = Instant::now();
            let report = ServiceInventoryReport {
                rdp: ServiceInventory {
                    listeners: vec![Listener {
                        address: "127.0.0.1".into(),
                        port: 3390,
                        process: Some("xrdp".into()),
                        pid: None,
                        owner: None,
                    }],
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut detection = ServerDetection {
                last: Some((key.clone(), Ok(report), started + Duration::from_secs(2))),
                action_port_update: Some((host.id.clone(), key, DesktopProtocol::Rdp, started, None)),
                ..Default::default()
            };
            assert_eq!(
                detection.take_action_port_update(&host, DesktopProtocol::Rdp),
                None
            );
            assert!(detection.action_port_update.is_none());
        }
    }

    #[test]
    fn action_failures_get_specific_hints_without_treating_unknown_text_as_known() {
        assert!(
            action_error_hint("Could not get lock /var/lib/dpkg/lock-frontend")
                .unwrap()
                .contains("package manager is busy")
        );
        assert!(action_error_hint("Unable to locate package xrdp")
            .unwrap()
            .contains("unavailable"));
        assert!(action_error_hint("user is not in the sudoers file").is_some());
        assert!(action_error_hint("bind: Address already in use")
            .unwrap()
            .contains("port is already in use"));
        assert!(action_error_hint("SELinux AVC: denied")
            .unwrap()
            .contains("do not disable SELinux"));
        assert!(action_error_hint("Unable to start the session")
            .unwrap()
            .contains("desktop session"));
        assert_eq!(action_error_hint("unexpected remote output"), None);
    }

    #[test]
    fn scan_failures_distinguish_ssh_auth_dns_refusal_and_timeout() {
        assert!(
            scan_error_hint("SSH scan failed: Permission denied (publickey)")
                .unwrap()
                .contains("authentication failed")
        );
        assert!(scan_error_hint("Could not resolve hostname example")
            .unwrap()
            .contains("resolved"));
        assert!(scan_error_hint("connect: Connection refused")
            .unwrap()
            .contains("refused"));
        assert!(scan_error_hint("Connection timed out")
            .unwrap()
            .contains("may be blocking"));
        assert_eq!(scan_error_hint("unclassified remote error"), None);
    }

    #[test]
    fn port_suggestion_uses_detected_listener_without_overriding_matching_port() {
        use crate::remote_desktop::setup::model::{Listener, ServiceInventory, VncDisplay};

        let service = ServiceInventory {
            listeners: vec![Listener {
                address: "0.0.0.0".into(),
                port: 5901,
                process: Some("Xtigervnc".into()),
                pid: Some(42),
                owner: Some("ubuntu".into()),
            }],
            ..Default::default()
        };
        assert_eq!(
            find_port_suggestion(&service, DesktopProtocol::Vnc, 5900),
            Some(5901)
        );
        assert_eq!(
            find_port_suggestion(&service, DesktopProtocol::Vnc, 5901),
            None
        );
        assert_eq!(
            find_port_suggestion(&Default::default(), DesktopProtocol::Vnc, 5900),
            None
        );

        let mut mixed = service.clone();
        mixed.listeners.push(Listener {
            address: "127.0.0.1".into(),
            port: 5999,
            process: Some("python3".into()),
            pid: Some(21),
            owner: None,
        });
        assert_eq!(detected_port(&mixed, DesktopProtocol::Vnc, 5999), Some(5901));

        let process_only = ServiceInventory {
            displays: vec![VncDisplay {
                display: ":1".into(),
                port: 5901,
                user: Some("ubuntu".into()),
            }],
            ..Default::default()
        };
        assert_eq!(
            detected_port(&process_only, DesktopProtocol::Vnc, 5900),
            Some(5901)
        );

        let display_is_more_specific_than_an_unrelated_listener = ServiceInventory {
            listeners: vec![Listener {
                address: "0.0.0.0".into(),
                port: 5900,
                process: Some("other-service".into()),
                pid: Some(12),
                owner: None,
            }],
            displays: process_only.displays,
            ..Default::default()
        };
        assert_eq!(
            detected_port(
                &display_is_more_specific_than_an_unrelated_listener,
                DesktopProtocol::Vnc,
                5900
            ),
            Some(5901)
        );
    }

    #[test]
    fn protocol_probe_state_is_scoped_to_host() {
        assert_ne!(
            probe_result_id("host-a", DesktopProtocol::Rdp),
            probe_result_id("host-b", DesktopProtocol::Rdp)
        );
        assert_ne!(
            probe_result_id("host-a", DesktopProtocol::Rdp),
            probe_result_id("host-a", DesktopProtocol::Vnc)
        );
    }

    #[test]
    fn tunnel_target_uses_listener_bind_address_safely() {
        use crate::remote_desktop::setup::model::Listener;
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

        let listener = |address: &str| Listener {
            address: address.into(),
            port: 5901,
            process: None,
            pid: None,
            owner: None,
        };
        let loopback = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(tunnel_target(&[listener("0.0.0.0")], 5901), loopback);
        assert_eq!(tunnel_target(&[listener("[::]")], 5901), loopback);
        assert_eq!(tunnel_target(&[listener("127.0.0.1")], 5901), loopback);
        assert_eq!(tunnel_target(&[listener("localhost")], 5901), loopback);
        assert_eq!(
            tunnel_target(&[listener("192.0.2.12")], 5901),
            Some(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 12)))
        );
        assert_eq!(
            tunnel_target(&[listener("2001:db8::12")], 5901),
            Some(IpAddr::V6("2001:db8::12".parse::<Ipv6Addr>().unwrap()))
        );
        assert_eq!(tunnel_target(&[listener("unknown")], 5901), None);
        assert_eq!(tunnel_target(&[listener("192.0.2.12")], 5900), None);
    }

    #[test]
    fn requires_transport_settings_for_tunneled_probes() {
        let request = ProbeRequest {
            host: "127.0.0.1".into(),
            port: 5900,
            protocol: DesktopProtocol::Vnc,
            rdp_security: RdpSecurity::Auto,
            ssh_host: None,
            tunnel_via_ssh: true,
            gateway: None,
            config_path: None,
        };
        assert!(run(&request, Duration::from_secs(1))
            .unwrap_err()
            .contains("host settings are unavailable"));
    }

    #[test]
    fn rejects_gateway_route_for_vnc_before_connecting() {
        let request = ProbeRequest {
            host: "127.0.0.1".into(),
            port: 5900,
            protocol: DesktopProtocol::Vnc,
            rdp_security: RdpSecurity::Auto,
            ssh_host: None,
            tunnel_via_ssh: false,
            gateway: Some("gateway.example.test".into()),
            config_path: None,
        };
        assert!(run(&request, Duration::from_secs(1))
            .unwrap_err()
            .contains("only be used for RDP"));
    }

    struct Peer {
        response: io::Cursor<Vec<u8>>,
        request: Vec<u8>,
    }

    impl Peer {
        fn new(response: &[u8]) -> Self {
            Self {
                response: io::Cursor::new(response.to_vec()),
                request: Vec::new(),
            }
        }
    }

    impl Read for Peer {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            self.response.read(bytes)
        }
    }

    impl Write for Peer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.request.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn checks_vnc_banner_and_security_without_sending_credentials() {
        let mut peer = Peer::new(b"RFB 003.008\n\x02\x01\x02");
        assert!(vnc(&mut peer).unwrap().contains("password"));
        assert_eq!(peer.request, b"RFB 003.008\n");
        assert!(vnc(&mut Peer::new(b"RFB 003.008\n\x01\x13")).is_err());
        assert!(vnc(&mut Peer::new(b"RFB 003.003\n\0\0\0\x02")).is_ok());
    }

    #[test]
    fn rejects_rdp_security_downgrade_and_malformed_reply() {
        let mut reply = [3, 0, 0, 19, 14, 0xd0, 0, 0, 0, 0, 0, 2, 0, 8, 0, 2, 0, 0, 0];
        let mut auto = Peer::new(&reply);
        assert!(rdp(&mut auto, RdpSecurity::Auto).is_ok());
        assert_eq!(auto.request[15], 11);
        assert!(rdp(&mut Peer::new(&reply), RdpSecurity::Nla).is_ok());
        reply[15] = 8;
        assert!(rdp(&mut Peer::new(&reply), RdpSecurity::Nla).is_ok());
        assert!(rdp(&mut Peer::new(&reply), RdpSecurity::Auto).is_ok());
        reply[15] = 1;
        assert!(rdp(&mut Peer::new(&reply), RdpSecurity::Nla).is_err());
        assert!(rdp(&mut Peer::new(&reply), RdpSecurity::Auto).is_ok());
        assert!(rdp(&mut Peer::new(&reply), RdpSecurity::Tls).is_ok());
        reply[3] = 255;
        assert!(rdp(&mut Peer::new(&reply), RdpSecurity::Auto).is_err());
    }

    // --- Service Manager UI polish tests ---

    #[test]
    fn classic_vnc_password_enforces_six_to_eight_characters() {
        use zeroize::Zeroizing;
        assert!(!ServerDetection::valid_vnc_password(&Zeroizing::new(
            "abc".to_owned()
        )));
        assert!(!ServerDetection::valid_vnc_password(&Zeroizing::new(
            "".to_owned()
        )));
        assert!(ServerDetection::valid_vnc_password(&Zeroizing::new(
            "abcdef".to_owned()
        )));
        assert!(ServerDetection::valid_vnc_password(&Zeroizing::new(
            "12345678".to_owned()
        )));
        assert!(!ServerDetection::valid_vnc_password(&Zeroizing::new(
            "123456789".to_owned()
        )));
    }

    #[test]
    fn report_owner_derives_from_display_user_then_ssh_user() {
        use super::super::setup::model::{ServiceInventoryReport, VncDisplay};
        let mut report = ServiceInventoryReport {
            user: Some("sshuser".into()),
            ..Default::default()
        };
        assert_eq!(ServerDetection::report_owner(&report), "sshuser");
        report.vnc.displays.push(VncDisplay {
            display: ":1".into(),
            port: 5901,
            user: Some("dispuser".into()),
        });
        assert_eq!(ServerDetection::report_owner(&report), "dispuser");
        assert_eq!(ServerDetection::report_vnc_display(&report), Some(1));
        assert_eq!(ServerDetection::report_pid(&report), None);
        report
            .vnc
            .listeners
            .push(super::super::setup::model::Listener {
                address: "127.0.0.1".into(),
                port: 5901,
                process: Some("Xtigervnc".into()),
                pid: Some(42),
                owner: None,
            });
        assert_eq!(ServerDetection::report_pid(&report), Some(42));
    }

    #[test]
    fn mix_tint_and_tier_fill_produce_deterministic_tonal_colors() {
        let p = crate::theme::ThemeMode::NocturnalCommand.palette();
        let base = p.bg_card;
        let accent = p.accent;
        let light = mix_tint(base, accent, 0.16);
        let dark = mix_tint(base, accent, 0.0);
        assert_ne!(light, dark);
        assert_eq!(dark, base);
        assert_eq!(tier_fill(&p, 1), p.bg_card);
        assert_ne!(tier_fill(&p, 2), tier_fill(&p, 4));
        let tint = tonal_fill(p.bg_card, p.accent, 16.0);
        assert_eq!(tint, mix_tint(p.bg_card, p.accent, 0.16));
    }

    #[test]
    fn all_themes_generate_borderless_service_manager_styling() {
        use crate::theme::ThemeMode;
        for theme in ThemeMode::all() {
            let palette = theme.palette();
            let visuals = palette.egui_visuals();
            assert_eq!(visuals.window_stroke, egui::Stroke::NONE);
            assert_eq!(visuals.widgets.noninteractive.bg_stroke, egui::Stroke::NONE);
            assert_eq!(visuals.widgets.inactive.bg_stroke, egui::Stroke::NONE);
            assert_eq!(visuals.widgets.hovered.bg_stroke, egui::Stroke::NONE);
            assert_eq!(visuals.widgets.active.bg_stroke, egui::Stroke::NONE);
        }
    }

    #[test]
    fn vnc_display_pill_math_matches_port_offset() {
        use super::super::setup::model::{ServiceInventory, ServiceInventoryReport, VncDisplay};
        let mut report = ServiceInventoryReport {
            vnc: ServiceInventory {
                displays: vec![VncDisplay {
                    display: ":1".into(),
                    port: 5901,
                    user: Some("ubuntu".into()),
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        let pill = service_display_pill(&report).unwrap();
        assert_eq!(pill, "Display :1 → :5901");
        report.vnc.displays.push(VncDisplay {
            display: ":3".into(),
            port: 5903,
            user: None,
        });
        assert_eq!(service_display_pill(&report).unwrap(), "Display :1 → :5901");
    }

    #[test]
    fn rdp_listener_pill_has_a_single_port_prefix() {
        use super::super::setup::model::{Listener, ServiceInventory, ServiceInventoryReport};
        let report = ServiceInventoryReport {
            rdp: ServiceInventory {
                listeners: vec![Listener {
                    address: "0.0.0.0".into(),
                    port: 3389,
                    process: None,
                    pid: None,
                    owner: None,
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(service_listener_pill(&report).as_deref(), Some("Port 3389"));
    }

    #[test]
    fn footer_actions_follow_service_state_and_report_unknown() {
        use super::super::setup::model::{ServiceInventory, ServiceInventoryReport, ServiceState};

        fn report_for(state: ServiceState) -> ServiceInventoryReport {
            let service = match state {
                ServiceState::NotInstalled => ServiceInventory {
                    installed: Some(false),
                    ..Default::default()
                },
                ServiceState::InstalledStopped => ServiceInventory {
                    installed: Some(true),
                    unit_present: Some(true),
                    ..Default::default()
                },
                ServiceState::RunningSystemd => ServiceInventory {
                    installed: Some(true),
                    unit_present: Some(true),
                    unit_active: Some(true),
                    ..Default::default()
                },
                ServiceState::RunningManual => ServiceInventory {
                    installed: Some(true),
                    manual_process: Some(true),
                    ..Default::default()
                },
                ServiceState::Failed => ServiceInventory {
                    installed: Some(true),
                    unit_present: Some(true),
                    unit_failed: Some(true),
                    ..Default::default()
                },
                ServiceState::Unknown => ServiceInventory::default(),
            };
            ServiceInventoryReport {
                rdp: service,
                ..Default::default()
            }
        }

        let labels = |state| {
            footer_actions(Some(&report_for(state)), DesktopProtocol::Rdp, false)
                .into_iter()
                .map(|(label, _, enabled)| (label, enabled))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(ServiceState::RunningSystemd),
            vec![("Restart", true), ("Stop", true)]
        );
        assert_eq!(
            labels(ServiceState::InstalledStopped),
            vec![("Start", true), ("Restart", true)]
        );
        assert_eq!(
            labels(ServiceState::Failed),
            vec![("Start", true), ("Restart", true)]
        );
        assert_eq!(labels(ServiceState::NotInstalled), vec![("Install", true)]);
        assert_eq!(
            labels(ServiceState::Unknown),
            vec![("Restart", false), ("Start", false)]
        );
        assert_eq!(
            footer_actions(
                Some(&report_for(ServiceState::RunningSystemd)),
                DesktopProtocol::Rdp,
                true
            )
            .into_iter()
            .map(|(label, _, enabled)| (label, enabled))
            .collect::<Vec<_>>(),
            vec![("Restart", false), ("Start", false)]
        );
    }

    #[test]
    fn missing_services_keep_an_install_path_for_automatic_and_manual_profiles() {
        use super::super::setup::model::{InitSystem, ServiceInventory, ServiceInventoryReport};

        let ubuntu = ServiceInventoryReport {
            os_id: Some("ubuntu".into()),
            init_system: Some(InitSystem::Systemd),
            package_manager: Some("apt".into()),
            rdp: ServiceInventory {
                installed: Some(false),
                ..Default::default()
            },
            vnc: ServiceInventory {
                installed: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(!needs_manual_install(Some(&ubuntu), DesktopProtocol::Rdp));
        assert!(!needs_manual_install(Some(&ubuntu), DesktopProtocol::Vnc));

        let windows = ServiceInventoryReport {
            os_id: Some("windows".into()),
            rdp: ServiceInventory {
                installed: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(needs_manual_install(Some(&windows), DesktopProtocol::Rdp));
        assert!(super::super::setup::manual::instructions(&windows, DesktopProtocol::Rdp, 3389).is_some());
    }

    #[test]
    fn display_helpers_use_friendly_copy_without_duplication() {
        assert_eq!(
            with_auth_notice_once("Handshake OK. Authentication was not tested."),
            "Handshake OK. Authentication was not tested."
        );
        assert_eq!(
            with_auth_notice_once("Handshake OK"),
            "Handshake OK. Authentication was not tested."
        );
        let (label, tooltip) = friendly_firewall_hint("ufw: sudo: a password is required");
        assert_eq!(label, "Firewall: unknown (needs sudo to check)");
        assert_eq!(tooltip, Some("ufw: sudo: a password is required"));
        let (label, tooltip) = friendly_firewall_hint("ufw: Status: active");
        assert_eq!(label, "ufw: Status: active");
        assert_eq!(tooltip, None);
        assert_eq!(
            format_history_timestamp("not a timestamp"),
            "not a timestamp"
        );
        let formatted = format_history_timestamp("2026-11-27T16:25:00+00:00");
        assert!(!formatted.contains('T'));
        assert!(formatted.contains("2026"));
    }

    #[test]
    fn installer_vnc_probe_targets_display_one_with_other_displays_present() {
        use super::super::setup::model::{Listener, ServiceInventory, VncDisplay};
        let mut service = ServiceInventory {
            listener_scan_complete: true,
            displays: vec![VncDisplay { display: ":1".into(), port: 5901, user: None }],
            listeners: vec![Listener {
                address: "127.0.0.1".into(), port: 5901, process: Some("Xvnc".into()), pid: None, owner: None,
            }],
            ..Default::default()
        };
        assert_eq!(setup_vnc_display_one_loopback_port(&service), Some(5901));
        let mut second = service.listeners[0].clone();
        second.port = 5902;
        second.address = "0.0.0.0".into();
        service.listeners.push(second);
        service.displays.push(VncDisplay { display: ":2".into(), port: 5902, user: None });
        assert_eq!(setup_vnc_display_one_loopback_port(&service), Some(5901));
        service.listeners.pop();
        service.displays.pop();
        let mut wildcard = service.listeners[0].clone();
        wildcard.address = "0.0.0.0".into();
        service.listeners.push(wildcard);
        assert_eq!(setup_vnc_display_one_loopback_port(&service), None);
        service.listeners.pop();
        service.listeners[0].process = None;
        assert_eq!(setup_vnc_display_one_loopback_port(&service), None);
        service.listeners[0].process = Some("Xvnc".into());
        service.listeners[0].address = "0.0.0.0".into();
        assert_eq!(setup_vnc_display_one_loopback_port(&service), None);
        service.listeners[0].address = "127.0.0.1".into();
        service.displays.clear();
        assert_eq!(setup_vnc_display_one_loopback_port(&service), None);
    }

    #[test]
    fn installer_probe_requires_ssh_and_strict_host_verification() {
        let mut host: crate::config::SshRemoteHost = serde_json::from_str(
            r#"{"id":"fixture","name":"Fixture","host":"example.invalid"}"#,
        ).unwrap();
        host.credential_ref = Some("fixture-reference".into());
        host.strict_host_key = false;
        let request = setup_tunnel_probe(&host, DesktopProtocol::Rdp, 3390);
        assert!(request.tunnel_via_ssh);
        assert_eq!(request.port, 3390);
        assert!(request.gateway.is_none());
        let ssh_host = request.ssh_host.unwrap();
        assert!(ssh_host.strict_host_key);
        assert!(ssh_host.credential_ref.is_none());
    }

    #[test]
    fn removal_verification_names_remaining_package_and_listener() {
        use crate::remote_desktop::setup::model::{
            InitSystem, ServiceInventory, ServiceInventoryReport,
        };

        let removed = ServiceInventoryReport {
            init_system: Some(InitSystem::Systemd),
            xrdp_sesman_unit_active: Some(false),
            xrdp_sesman_unit_enabled: Some(false),
            rdp: ServiceInventory {
                installed: Some(false),
                listener_scan_complete: true,
                unit_active: Some(false),
                unit_enabled: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(removal_verification_failure(&removed, DesktopProtocol::Rdp), None);
        assert!(removal_verification_failure(
            &ServiceInventoryReport {
                rdp: ServiceInventory {
                    listener_scan_complete: false,
                    ..removed.rdp.clone()
                },
                ..removed.clone()
            },
            DesktopProtocol::Rdp
        )
        .unwrap()
        .contains("listener scan did not complete"));
        let leftover_sesman = ServiceInventoryReport {
            xrdp_sesman_unit_active: Some(true),
            ..removed.clone()
        };
        assert!(removal_verification_failure(&leftover_sesman, DesktopProtocol::Rdp)
            .unwrap()
            .contains("session manager is still active"));
        let unknown_sesman = ServiceInventoryReport {
            xrdp_sesman_unit_active: None,
            ..removed.clone()
        };
        assert!(removal_verification_failure(&unknown_sesman, DesktopProtocol::Rdp)
            .unwrap()
            .contains("session-manager state is unknown"));
        let enabled_xrdp = ServiceInventoryReport {
            rdp: ServiceInventory {
                unit_enabled: Some(true),
                ..removed.rdp.clone()
            },
            ..removed.clone()
        };
        assert!(removal_verification_failure(&enabled_xrdp, DesktopProtocol::Rdp)
            .unwrap()
            .contains("xrdp service is still enabled"));

        let remaining = ServiceInventoryReport {
            init_system: Some(InitSystem::Systemd),
            xrdp_sesman_unit_active: Some(false),
            rdp: ServiceInventory {
                installed: None,
                listeners: vec![crate::remote_desktop::setup::model::Listener {
                    address: "0.0.0.0".into(),
                    port: 3389,
                    process: Some("xrdp".into()),
                    pid: Some(456),
                    owner: Some("alice".into()),
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        let failure = removal_verification_failure(&remaining, DesktopProtocol::Rdp).unwrap();
        assert!(failure.contains("installation state is unknown"));
        assert!(failure.contains("xrdp still listens on 0.0.0.0:3389 (PID: 456, owner: alice)"));

        let vnc_removed = ServiceInventoryReport {
            vnc: ServiceInventory {
                installed: Some(false),
                listener_scan_complete: true,
                manual_process: Some(false),
                unit_present: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(removal_verification_failure(&vnc_removed, DesktopProtocol::Vnc), None);
        let vnc_unknown = ServiceInventoryReport {
            vnc: ServiceInventory {
                unit_present: None,
                ..vnc_removed.vnc.clone()
            },
            ..vnc_removed.clone()
        };
        assert!(removal_verification_failure(&vnc_unknown, DesktopProtocol::Vnc)
            .unwrap()
            .contains("VNC service inventory is unknown"));
        let vnc_process_unknown = ServiceInventoryReport {
            vnc: ServiceInventory {
                manual_process: None,
                ..vnc_removed.vnc.clone()
            },
            ..vnc_removed.clone()
        };
        assert!(removal_verification_failure(&vnc_process_unknown, DesktopProtocol::Vnc)
            .unwrap()
            .contains("VNC process scan is unknown"));
        let enabled_vnc = ServiceInventoryReport {
            vnc: ServiceInventory {
                unit_present: Some(true),
                unit_active: Some(false),
                unit_enabled: Some(true),
                ..vnc_removed.vnc.clone()
            },
            ..vnc_removed
        };
        assert!(removal_verification_failure(&enabled_vnc, DesktopProtocol::Vnc)
            .unwrap()
            .contains("VNC service is still enabled"));
    }

    #[test]
    fn session_removal_requires_confirmed_file_and_marker_absence() {
        use crate::remote_desktop::setup::model::ServiceInventoryReport;

        for protocol in [DesktopProtocol::Rdp, DesktopProtocol::Vnc] {
            assert_eq!(
                session_removal_verification_failure(
                    &ServiceInventoryReport {
                        rdp_session_file: (protocol == DesktopProtocol::Rdp).then_some(false),
                        vnc_session_file: (protocol == DesktopProtocol::Vnc).then_some(false),
                        ..Default::default()
                    },
                    protocol
                ),
                None
            );
            assert_eq!(
                session_removal_verification_failure(
                    &ServiceInventoryReport {
                        rdp_session_file: (protocol == DesktopProtocol::Rdp).then_some(true),
                        vnc_session_file: (protocol == DesktopProtocol::Vnc).then_some(true),
                        ..Default::default()
                    },
                    protocol
                ),
                Some("a session file remains")
            );
            assert_eq!(
                session_removal_verification_failure(&ServiceInventoryReport::default(), protocol),
                Some("session-file state is unknown")
            );
            let owned = match protocol {
                DesktopProtocol::Rdp => ServiceInventoryReport {
                    rdp_session_owned: Some("debian".into()),
                    rdp_session_file: Some(false),
                    ..Default::default()
                },
                DesktopProtocol::Vnc => ServiceInventoryReport {
                    vnc_session_owned: Some("legacy".into()),
                    vnc_session_file: Some(false),
                    ..Default::default()
                },
            };
            assert_eq!(
                session_removal_verification_failure(&owned, protocol),
                Some("the Server Launcher ownership marker remains")
            );
        }
    }
}
