use super::{active_for_save, Fixture, PHRASE};
use crate::{
    config::{ConfigFile, RemoteDesktopSettings},
    remote_desktop::{
        credentials::DesktopProtocol::{Rdp, Vnc},
        session::bootstrap,
    },
};
use std::fs;

const EXACT: &[u8] = br#"{
    "servers": [],
    "ssh_hosts": [
        {"id":"direct","name":"Direct VNC","host":"direct.invalid","use_agent":false,
         "vnc":{"enabled":true,"tunnel_via_ssh":false}},
        {"id":"agent","name":"RDP tunnel","host":"agent.invalid","use_agent":true,
         "rdp":{"enabled":true,"tunnel_via_ssh":true}},
        {"id":"key","name":"VNC tunnel","host":"key.invalid","use_agent":false,
         "key_path":"/fixture-only/not-an-actual-key",
         "vnc":{"enabled":true,"tunnel_via_ssh":true}}
    ],
    "remote_desktop":{"show_live_fps":true}
}"#;

#[test]
fn exact_authenticated_owner_frames_direct_and_tunnel_options_without_ambient_load() {
    let fixture = Fixture::new(EXACT);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let owner = active_for_save(&fixture, PHRASE);
    fs::write(fixture.legacy(), b"synthetic legacy decoy").unwrap();
    for (id, protocol, key, agent) in [
        ("direct", Vnc, "", false),
        ("agent", Rdp, "", true),
        ("key", Vnc, "/fixture-only/not-an-actual-key", false),
    ] {
        let mut frame = owner.credential_free_viewer_frame(id, protocol).unwrap();
        assert!(frame.len() <= 8 + 64 * 1024);
        frame.extend_from_slice(b"f");
        let mut queue = frame.as_slice();
        let (host, settings) = bootstrap::select_startup(
            id,
            true,
            || bootstrap::read(&mut queue, id, protocol),
            || panic!("inherited input may not read ambient settings"),
        )
        .unwrap();
        let host = host.unwrap();
        assert_eq!(queue, b"f");
        assert_eq!(host.id, id);
        assert_eq!(host.host, format!("{id}.invalid"));
        assert_eq!(host.key_path, key);
        assert_eq!(host.use_agent, agent);
        assert!(host.password.is_empty() && host.credential_ref.is_none());
        assert_eq!(host.rdp.is_some(), protocol == Rdp);
        assert_eq!(host.vnc.is_some(), protocol == Vnc);
        assert!(settings.show_live_fps);
    }
    assert_eq!(fs::read(fixture.legacy()).unwrap(), b"synthetic legacy decoy");
}

#[test]
fn wrong_or_retired_owner_and_malformed_frames_do_not_borrow_legacy_settings() {
    let fixture = Fixture::new(EXACT);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut owner = active_for_save(&fixture, PHRASE);
    assert!(owner.credential_free_viewer_frame("unknown", Vnc).is_err());
    assert!(owner.credential_free_viewer_frame("direct", Rdp).is_err());
    let frame = owner.credential_free_viewer_frame("agent", Rdp).unwrap();
    for (raw, id, protocol) in [
        (frame.as_slice(), "direct", Rdp),
        (frame.as_slice(), "agent", Vnc),
        (&frame[..frame.len() - 1], "agent", Rdp),
        (b"SLD1\xff\xff\xff\xff".as_slice(), "agent", Rdp),
    ] {
        assert!(bootstrap::select_startup(
            id, true, || bootstrap::read(&mut &raw[..], id, protocol),
            || panic!("invalid inherited input must not fall back"),
        ).is_err());
    }
    fs::write(fixture.stage().join(".settings-save-pending"), b"synthetic failed save").unwrap();
    let config = owner.config().unwrap().clone();
    assert!(owner.save(&config).is_err());
    assert!(owner.credential_free_viewer_frame("direct", Vnc).is_err());
}

#[test]
fn protected_subset_refuses_saved_auth_but_legacy_selection_is_unchanged() {
    let config: ConfigFile = serde_json::from_slice(EXACT).unwrap();
    let settings = RemoteDesktopSettings::default();
    let mut host = config.ssh_hosts[1].clone();
    host.password = "inline fixture".into();
    assert!(bootstrap::encode_protected_credential_free(&host, Rdp, &settings).is_err());
    host.password.clear();
    host.credential_ref = Some("ssh provider fixture".into());
    assert!(bootstrap::encode_protected_credential_free(&host, Rdp, &settings).is_err());
    host.credential_ref = None;
    host.rdp.as_mut().unwrap().credential_ref = Some("desktop provider fixture".into());
    assert!(bootstrap::encode_protected_credential_free(&host, Rdp, &settings).is_err());
    host.rdp.as_mut().unwrap().credential_ref = None;
    host.use_agent = false;
    assert!(bootstrap::encode_protected_credential_free(&host, Rdp, &settings).is_err());

    let mut direct = config.ssh_hosts[0].clone();
    direct.vnc.as_mut().unwrap().username = "synthetic user".into();
    assert!(bootstrap::encode_protected_credential_free(&direct, Vnc, &settings).is_err());
    direct.vnc.as_mut().unwrap().username.clear();
    direct.vnc.as_mut().unwrap().playback_over_ssh = true;
    assert!(bootstrap::encode_protected_credential_free(&direct, Vnc, &settings).is_err());

    let (legacy, legacy_settings) = bootstrap::select_startup(
        "agent", false, || panic!("standalone launch must not consult inherited stdin"), || config,
    )
    .unwrap();
    assert_eq!(legacy.unwrap().id, "agent");
    assert!(legacy_settings.show_live_fps);
}
