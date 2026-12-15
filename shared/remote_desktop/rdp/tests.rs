#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_negotiation_config_is_account_free_and_legacy_keeps_its_cookie() {
        let host: SshRemoteHost = serde_json::from_str(
            r#"{"id":"fixture","name":"Fixture","host":"certificate.invalid","user":"fixture-account"}"#,
        ).unwrap();
        let profile = RdpProfile {
            same_username_as_ssh: true,
            domain: "fixture-domain".into(),
            ..Default::default()
        };
        let before_auth = config_before_login(&profile, None, None);
        assert!(before_auth.domain.is_none());
        assert!(matches!(
            &before_auth.credentials,
            connector::Credentials::UsernamePassword { username, password }
                if username.is_empty() && password.is_empty()
        ));
        let initial_pdu = |config| {
            let mut connector = connector::ClientConnector::new(config, SocketAddr::from(([127, 0, 0, 1], 0)));
            let mut message = WriteBuf::new();
            connector.step(&[], None, &mut message).unwrap();
            message.filled().to_vec()
        };
        let cleartext = initial_pdu(before_auth);
        let ordinary = initial_pdu(config(&host, &profile, "fixture-secret-input", None, None));
        let contains = |wire: &[u8], key: &[u8]| wire.windows(key.len()).any(|part| part == key);
        assert!(contains(&ordinary, b"mstshash="));
        for hidden in [&b"mstshash="[..], b"fixture-account", b"fixture-domain", b"fixture-secret-input"] {
            assert!(!contains(&cleartext, hidden));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn actual_x224_and_tls_do_not_release_login_before_pin_and_fresh_approval() {
        use crate::remote_desktop::trust::fixture_key::{LEAF, TEST_KEY};
        use base64::{engine::general_purpose::STANDARD, Engine};
        use ironrdp::{core::{decode, encode_vec}, pdu::{nego::{ConnectionConfirm, ConnectionRequest, ResponseFlags, SecurityProtocol}, x224::X224}};
        use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
        use sha2::{Digest, Sha256};
        use std::{cell::Cell, os::unix::net::UnixStream};

        let host: SshRemoteHost = serde_json::from_str(r#"{"id":"fixture","name":"Fixture","host":"certificate.invalid","user":"fixture-account"}"#).unwrap();
        let profile = RdpProfile { same_username_as_ssh: true, domain: "fixture-domain".into(), ..Default::default() };
        let der = STANDARD.decode(LEAF).unwrap();
        let digest = format!("{:x}", Sha256::digest(&der));
        let server = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions().unwrap().with_no_client_auth()
            .with_single_cert(vec![der.into()], PrivateKeyDer::from(PrivatePkcs8KeyDer::from(STANDARD.decode(TEST_KEY).unwrap())))
            .unwrap();
        let server = Arc::new(server);
        for case in ["approved", "mismatch", "stale"] {
            let (stream, mut peer) = UnixStream::pair().unwrap();
            for socket in [&stream, &peer] {
                socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                socket.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
            }
            let server = server.clone();
            let peer = std::thread::spawn(move || {
                let mut head = [0; 4];
                peer.read_exact(&mut head).unwrap();
                let len = usize::from(u16::from_be_bytes([head[2],head[3]]));
                assert!((4..=1024).contains(&len));
                let mut message = vec![0;len]; message[..4].copy_from_slice(&head);
                peer.read_exact(&mut message[4..]).unwrap();
                let initial: X224<ConnectionRequest> = decode(&message).unwrap();
                assert!(initial.0.nego_data.is_none(), "no pre-TLS username cookie");
                for secret in [b"fixture-domain".as_slice(), b"fixture-secret-input"] {
                    assert!(!message.windows(secret.len()).any(|bytes| bytes == secret));
                }
                let confirmation = X224(ConnectionConfirm::Response { flags: ResponseFlags::empty(), protocol: SecurityProtocol::HYBRID });
                peer.write_all(&encode_vec(&confirmation).unwrap()).unwrap();
                let mut tls = rustls::ServerConnection::new(server).unwrap();
                while tls.is_handshaking() {
                    // The fixture stops before CredSSP and may close before
                    // this peer consumes the last client TLS record.
                    if tls.complete_io(&mut peer).is_err() { break; }
                }
                if let Ok(bytes) = rustls::StreamOwned::new(tls, peer).read(&mut [0]) {
                    assert_eq!(bytes, 0, "no application login bytes should leave this fixture");
                }
            });
            let mut connector = connector::ClientConnector::new(config_before_login(&profile, None, None), SocketAddr::from(([127,0,0,1],0)));
            let pin = if case == "mismatch" { "a".repeat(64) } else { digest.clone() };
            let callbacks = Cell::new(0);
            let result = tls::negotiate(Framed::new(stream), &mut connector, ServerName::try_from(host.host.clone()).unwrap(), |provider| {
                Ok(Arc::new(Verifier::with_policy(ExactPin(pin), None, provider, |_,_| panic!("pinned attempts cannot fall back to prompting"))))
            }, |config| {
                callbacks.set(callbacks.get() + 1);
                assert!(config.domain.is_none());
                if case == "stale" { return Err(error("Synthetic parent withdrew its live approval.")); }
                set_connector_login(config, &host, &profile, "fixture-secret-input");
                Ok(())
            });
            assert_eq!(result.is_ok(), case == "approved");
            assert_eq!(callbacks.get(), if case == "mismatch" { 0 } else { 1 });
            let connector::Credentials::UsernamePassword { username, password } = &connector.config.credentials else { panic!("wrong login type") };
            assert_eq!((username.as_str(), connector.config.domain.as_deref(), password.as_str()), if case == "approved" {
                ("fixture-account", Some("fixture-domain"), "fixture-secret-input")
            } else { ("", None, "") });
            drop(result);
            peer.join().unwrap();
        }
    }

    #[test]
    fn local_pointer_mode_disables_server_cursor_rendering() {
        let host = SshRemoteHost {
            id: "test".into(),
            name: "Test".into(),
            host: "127.0.0.1".into(),
            port: 22,
            user: "user".into(),
            key_path: String::new(),
            password: String::new(),
            credential_ref: None,
            remote_cwd: String::new(),
            use_agent: true,
            strict_host_key: false,
            rdp: None,
            vnc: None,
        };
        let config = config(&host, &RdpProfile::default(), "", None, None);

        assert!(!config.enable_server_pointer);
        assert!(!config.pointer_software_rendering);
    }

    #[test]
    fn graphics_capabilities_never_advertise_avc_without_a_decoder() {
        use ironrdp_egfx::pdu::{
            CapabilitiesV107Flags, CapabilitiesV10Flags, CapabilitiesV103Flags,
            CapabilitiesV104Flags, CapabilitiesV81Flags, CapabilitySet,
        };

        let capabilities = EgfxHandler {
            color_profile: RdpColorProfile::Automatic,
            avc_enabled: false,
        }
        .capabilities();
        assert!(capabilities.iter().all(|capability| match capability {
            CapabilitySet::V8_1 { flags } => {
                !flags.contains(CapabilitiesV81Flags::AVC420_ENABLED)
            }
            CapabilitySet::V10 { flags } | CapabilitySet::V10_2 { flags } => {
                flags.contains(CapabilitiesV10Flags::AVC_DISABLED)
            }
            CapabilitySet::V10_3 { flags } => {
                flags.contains(CapabilitiesV103Flags::AVC_DISABLED)
            }
            CapabilitySet::V10_4 { flags }
            | CapabilitySet::V10_5 { flags }
            | CapabilitySet::V10_6 { flags }
            | CapabilitySet::V10_6Err { flags } => {
                flags.contains(CapabilitiesV104Flags::AVC_DISABLED)
            }
            CapabilitySet::V10_7 { flags } => {
                flags.contains(CapabilitiesV107Flags::AVC_DISABLED)
            }
            CapabilitySet::V8 { .. } => true,
            CapabilitySet::V10_1 => false,
        }));
    }

    #[test]
    fn graphics_capabilities_advertise_avc_when_a_decoder_is_loaded() {
        use ironrdp_egfx::pdu::{CapabilitiesV81Flags, CapabilitySet};

        let capabilities = EgfxHandler {
            color_profile: RdpColorProfile::GfxAvc420,
            avc_enabled: true,
        }
        .capabilities();
        assert!(capabilities.iter().any(|capability| matches!(
            capability,
            CapabilitySet::V8_1 { flags }
                if flags.contains(CapabilitiesV81Flags::AVC420_ENABLED)
        )));
    }

    #[test]
    fn prepares_damage_pixels_outside_the_shared_framebuffer() {
        let data = [
            255, 0, 0, 0, 0, 255, 0, 0, 91, 91, 91, 91, 0, 0, 255, 0, 255, 255, 255, 0,
        ];
        let regions = [Region {
            origin: [0, 0],
            size: [2, 2],
        }];
        let mut pixels = Vec::new();
        let mut merged = Vec::new();
        let prepared = prepare_damage(&regions, &data, 12, 2, 2, &mut pixels, &mut merged).unwrap();
        assert_eq!(prepared, [(regions[0], 0..4)]);
        assert_eq!(
            pixels,
            [
                egui::Color32::RED,
                egui::Color32::GREEN,
                egui::Color32::BLUE,
                egui::Color32::WHITE,
            ]
        );
    }

    #[test]
    fn rejects_damage_outside_decoded_image_data() {
        let mut pixels = Vec::new();
        let mut merged = Vec::new();
        let result = prepare_damage(
            &[Region {
                origin: [0, 1],
                size: [1, 1],
            }],
            &[0, 0, 0, 0],
            4,
            1,
            2,
            &mut pixels,
            &mut merged,
        );
        assert!(result.is_err());
    }

    #[test]
    fn coalesces_damage_larger_than_the_frame_into_one_bounded_upload() {
        let data = [255, 0, 0, 0, 0, 255, 0, 0];
        let region = Region {
            origin: [0, 0],
            size: [2, 1],
        };
        let mut pixels = Vec::new();
        let mut merged = Vec::new();
        let prepared =
            prepare_damage(&[region, region], &data, 8, 2, 1, &mut pixels, &mut merged).unwrap();
        assert_eq!(prepared, [(region, 0..2)]);
        assert_eq!(pixels, [egui::Color32::RED, egui::Color32::GREEN]);
    }

    #[test]
    fn adjoining_tiles_do_not_force_an_entire_frame() {
        let regions = (0..=MAX_RDP_DAMAGE_REGIONS)
            .map(|x| Region { origin: [x, 1], size: [1, 1] })
            .collect::<Vec<_>>();
        let mut pixels = Vec::new();
        let mut merged = Vec::new();
        let data = [42; 64 * 4 * 3];
        let prepared = prepare_damage(&regions, &data, 64 * 4, 64, 3, &mut pixels, &mut merged).unwrap();
        let count = regions.len();
        assert_eq!(prepared, [(Region { origin: [0, 1], size: [count, 1] }, 0..count)]);
        assert_eq!(pixels, vec![egui::Color32::from_gray(42); count]);
    }

    #[test]
    fn falls_back_to_one_frame_for_too_many_disjoint_damage_regions() {
        let regions = (0..=MAX_RDP_DAMAGE_REGIONS)
            .map(|index| Region {
                origin: [index * 2, 0],
                size: [1, 1],
            })
            .collect::<Vec<_>>();
        let data = vec![0; 4 * 65];
        let mut pixels = Vec::new();
        let mut merged = Vec::new();

        let prepared = prepare_damage(
            &regions,
            &data,
            65 * 4,
            65,
            1,
            &mut pixels,
            &mut merged,
        )
        .unwrap();

        assert_eq!(
            prepared,
            [(Region { origin: [0, 0], size: [65, 1] }, 0..65)]
        );
    }

    #[test]
    fn overlapping_damage_does_not_trigger_a_full_frame_conversion() {
        let data = [255, 0, 0, 0, 0, 255, 0, 0, 0, 0, 255, 0, 255, 255, 255, 0];
        let regions = [
            Region {
                origin: [0, 0],
                size: [2, 1],
            },
            Region {
                origin: [1, 0],
                size: [2, 1],
            },
        ];
        let mut pixels = Vec::new();
        let mut merged = Vec::new();
        let prepared =
            prepare_damage(&regions, &data, 16, 4, 1, &mut pixels, &mut merged).unwrap();
        assert_eq!(
            prepared,
            [(
                Region {
                    origin: [0, 0],
                    size: [3, 1]
                },
                0..3
            )]
        );
        assert_eq!(pixels.len(), 3);
    }

    #[test]
    fn administrative_session_requests_session_zero_only_when_enabled() {
        use ironrdp::pdu::gcc::{RedirectionFlags, RedirectionVersion};

        assert!(administrative_cluster_data(false).is_none());
        let cluster = administrative_cluster_data(true).unwrap();
        assert!(cluster
            .flags
            .contains(RedirectionFlags::REDIRECTION_SUPPORTED));
        assert!(cluster
            .flags
            .contains(RedirectionFlags::REDIRECTED_SESSION_FIELD_VALID));
        assert_eq!(cluster.redirection_version, RedirectionVersion::V5);
        assert_eq!(cluster.redirected_session_id, 0);
    }

    #[test]
    fn security_modes_never_enable_legacy_rdp_security() {
        let host = SshRemoteHost {
            id: "test".into(),
            name: "Test".into(),
            host: "host.example".into(),
            port: 22,
            user: "user".into(),
            key_path: String::new(),
            password: String::new(),
            credential_ref: None,
            remote_cwd: String::new(),
            use_agent: true,
            strict_host_key: false,
            rdp: None,
            vnc: None,
        };

        for (security, tls, credssp) in [
            (RdpSecurity::Auto, true, true),
            (RdpSecurity::Nla, false, true),
            (RdpSecurity::Tls, true, false),
        ] {
            let profile = RdpProfile {
                security,
                ..Default::default()
            };
            let config = config(&host, &profile, "test-password", None, None);
            assert_eq!((config.enable_tls, config.enable_credssp), (tls, credssp));
            assert!(!config.enable_standard_rdp_security);
            assert!(config.enable_audio_playback);
        }

        let profile = RdpProfile {
            audio: Audio::Off,
            ..Default::default()
        };
        assert!(!config(&host, &profile, "test-password", None, None).enable_audio_playback);
        assert!(!config(&host, &profile, "test-password", None, None).enable_audio_capture);
        let ssh_audio = RdpProfile { audio: Audio::Ssh, ..RdpProfile::default() };
        let ssh_config = config(&host, &ssh_audio, "test-password", None, None);
        assert!(!ssh_config.enable_audio_playback);
        assert_eq!(ssh_config.audio_playback_mode(), connector::AudioPlaybackMode::Server);
        let profile = RdpProfile {
            mic: true,
            ..Default::default()
        };
        assert!(config(&host, &profile, "test-password", None, None).enable_audio_capture);
    }

    #[test]
    fn matches_monitor_dimensions_and_handles_missing_monitor_info() {
        let profile = RdpProfile {
            resolution: Resolution::MatchLocalScreen,
            ..Default::default()
        };
        assert_eq!(
            initial_dimensions(&profile, Some([2560, 1440]), None),
            [2560, 1440]
        );
        assert_eq!(initial_dimensions(&profile, None, None), [1280, 720]);
    }

    #[test]
    fn fit_window_uses_measured_canvas_dimensions_for_initial_session() {
        let profile = RdpProfile::default();
        assert_eq!(
            initial_dimensions(&profile, Some([2560, 1440]), Some([1350, 666])),
            [1350, 666]
        );
    }

    #[test]
    fn normalizes_remote_resize_and_respects_server_area() {
        assert_eq!(display_dimensions(1001, 9000), [1000, 4096]);
        assert_eq!(display_dimensions(1, 1), [200, 200]);
        assert_eq!(fit_server_limit(1024, 768, 1_000_000), Some([1024, 768]));
        assert_eq!(fit_server_limit(200, 4096, 40_000), Some([200, 200]));
        assert!(fit_server_limit(200, 200, 39_999).is_none());
        let [width, height] = fit_server_limit(4000, 3000, 510_000).unwrap();
        assert!(width % 2 == 0 && width * height <= 510_000);
    }

    #[test]
    fn gfx_profile_limits_advertised_capabilities() {
        let rfx = EgfxHandler {
            color_profile: RdpColorProfile::GfxRfx,
            avc_enabled: false,
        }
        .capabilities();
        assert!(matches!(
            rfx.as_slice(),
            [ironrdp_egfx::pdu::CapabilitySet::V8 { .. }]
        ));

        let progressive = EgfxHandler {
            color_profile: RdpColorProfile::GfxRfxProgressive,
            avc_enabled: false,
        }
        .capabilities();
        assert!(matches!(
            progressive.as_slice(),
            [ironrdp_egfx::pdu::CapabilitySet::V10_7 { flags }]
                if flags.contains(ironrdp_egfx::pdu::CapabilitiesV107Flags::AVC_DISABLED)
        ));
    }
}
