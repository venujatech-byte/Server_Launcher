use super::*;
use launcher_core::vault::profile::{ConfigRoot, ConfigRootResolution, LegacyAccess};
use std::{
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
};

const LOCAL: &str = r#"{"servers":[],"ssh_hosts":[]}"#;

fn fixture(source: &str) -> (tempfile::TempDir, ConfigRoot, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let ConfigRootResolution::Resolved(root) =
        ConfigRoot::resolve(Some(temp.path().as_os_str()), None).unwrap()
    else {
        panic!("fixture config root is missing");
    };
    let profile = temp.path().join("server-launcher");
    fs::DirBuilder::new().mode(0o700).create(&profile).unwrap();
    let path = profile.join("servers.json");
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    (temp, root, path)
}

fn live_config(source: &str) -> ConfigFile {
    let mut config: ConfigFile = serde_json::from_str(source).unwrap();
    (config.theme, config.journal_refresh_interval) =
        runtime_settings::RuntimeSettings::load(&config).saved_fields();
    config
}

#[test]
fn first_use_source_must_still_match_the_unmodified_live_snapshot() {
    let (_fixture, root, path) = fixture(LOCAL);
    let cfg = live_config(LOCAL);
    let lease = LegacyAccess::reserve(&path).unwrap().unwrap();
    let stamp = inspect_first_protection(&root, &cfg).unwrap();
    assert!(inspect_first_protection(
        &root,
        &ConfigFile {
            accent_color: Some("#112233".into()),
            ..cfg
        }
    )
    .is_err());
    drop(lease);

    fs::write(&path, format!(" {LOCAL}\n")).unwrap();
    assert!(
        matches!(review_first_protection(root, &stamp), Err(err) if err.contains("changed during restart"))
    );
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn first_use_accepts_older_local_settings_without_ssh_hosts() {
    let source = r#"{"servers":[]}"#;
    let (_fixture, root, path) = fixture(source);
    let stamp = inspect_first_protection(&root, &live_config(source)).unwrap();
    let (_review, _, _) = review_first_protection(root, &stamp).unwrap();
    assert_eq!(fs::read(&path).unwrap(), source.as_bytes());
}

#[test]
fn first_use_reviews_a_typed_legacy_server_array() {
    let source = r#"[{"key":"legacy","name":"Legacy","command":"fixture only"}]"#;
    let (_fixture, root, path) = fixture(source);
    let mut config = ConfigFile {
        servers: serde_json::from_str(source).unwrap(),
        ..ConfigFile::default()
    };
    (config.theme, config.journal_refresh_interval) =
        runtime_settings::RuntimeSettings::load(&config).saved_fields();
    let stamp = inspect_first_protection(&root, &config).unwrap();
    let (_, preview, _) = review_first_protection(root, &stamp).unwrap();
    assert_eq!(preview.servers, 1);
    assert_eq!(fs::read(path).unwrap(), source.as_bytes());
}

#[test]
fn first_use_binds_direct_rdp_trust_to_the_review() {
    use crate::remote_desktop::trust::{LegacyPinStore, PinStore};
    let source = r#"{"servers":[],"ssh_hosts":[{"id":"rdp","name":"Direct","host":"fixture.invalid","rdp":{"enabled":true}}]}"#;
    let (_fixture, root, path) = fixture(source);
    let config = live_config(source);
    let original = LegacyPinStore::new(&path, &config.ssh_hosts[0]);
    original.persist(&"a".repeat(64)).unwrap();
    let stamp = inspect_first_protection(&root, &config).unwrap();
    let (_review, _, trust) = review_first_protection(root, &stamp).unwrap();
    assert_eq!(trust.count(), 1);
    assert!(trust.verify().is_ok());

    fs::remove_dir_all(path.with_file_name("rdp-trust")).unwrap();
    original.persist(&"b".repeat(64)).unwrap();
    assert!(trust.verify().is_err());
    assert_eq!(fs::read(path).unwrap(), source.as_bytes());
}

#[test]
fn approved_permission_repair_tightens_only_the_inactive_directory() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let (_fixture, root, path) = fixture(LOCAL);
    let profile = path.parent().unwrap();
    fs::set_permissions(profile, fs::Permissions::from_mode(0o755)).unwrap();
    root.make_legacy_directory_private().unwrap();
    assert_eq!(fs::metadata(profile).unwrap().mode() & 0o777, 0o700);
    assert_eq!(fs::read(&path).unwrap(), LOCAL.as_bytes());

    fs::create_dir(profile.join(".launcher-vault.preparing")).unwrap();
    fs::set_permissions(profile, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(root.make_legacy_directory_private().is_err());
    assert_eq!(fs::metadata(profile).unwrap().mode() & 0o777, 0o755);
}

#[test]
fn first_use_refuses_autostart_or_unsupported_credentials() {
    for (setting, diagnostic) in [
        (r#""app_autostart":true"#, "automatic startup"),
        (
            r#""scripts":[{"id":"s","name":"fixture","script":"not executed","autostart":true}]"#,
            "automatic startup",
        ),
    ] {
        let source = format!(r#"{{"servers":[],"ssh_hosts":[],{setting}}}"#);
        let (_fixture, root, path) = fixture(&source);
        let cfg = live_config(&source);
        assert!(
            matches!(inspect_first_protection(&root, &cfg), Err(err) if err.contains(diagnostic))
        );
        assert_eq!(fs::read(&path).unwrap(), source.as_bytes());
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }
    for (auth, diagnostic) in [
        (r#","use_agent":false"#, "key file or SSH agent"),
        (
            r#","credential_ref":"fixture-never-lookup""#,
            "unsupported saved credential reference",
        ),
    ] {
        let source = format!(
            r#"{{"servers":[],"ssh_hosts":[{{"id":"h","name":"fixture","host":"fixture.invalid"{auth}}}]}}"#
        );
        let (_fixture, root, path) = fixture(&source);
        assert!(
            matches!(review_first_protection(root, &[0; 32]), Err(err) if err.contains(diagnostic))
        );
        assert_eq!(fs::read(&path).unwrap(), source.as_bytes());
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }
}

#[test]
fn first_use_checks_each_remote_route_without_changing_the_source() {
    use crate::remote_desktop::profile::{RdpProfile, VncProfile};

    let mut config = live_config(
        r#"{"servers":[],"ssh_hosts":[{"id":"h","name":"fixture","host":"fixture.invalid","use_agent":true}]}"#,
    );
    let source = serde_json::to_string(&config).unwrap();
    let (_fixture, root, _) = fixture(&source);
    assert!(inspect_first_protection(&root, &config).is_ok());

    config.ssh_hosts[0].rdp = Some(RdpProfile {
        enabled: true,
        username: "reviewed-user".into(),
        ..RdpProfile::default()
    });
    let source = serde_json::to_string(&config).unwrap();
    let (_fixture, root, path) = fixture(&source);
    let stamp = inspect_first_protection(&root, &config).unwrap();
    let (_, preview, _) = review_first_protection(root, &stamp).unwrap();
    assert_eq!(preview.ssh_hosts, 1);
    assert_eq!(fs::read(&path).unwrap(), source.as_bytes());

    config.ssh_hosts[0].rdp.as_mut().unwrap().tunnel_via_ssh = true;
    let source = serde_json::to_string(&config).unwrap();
    let (_fixture, root, _) = fixture(&source);
    assert!(inspect_first_protection(&root, &config).is_ok());

    config.ssh_hosts[0].rdp = None;
    config.ssh_hosts[0].vnc = Some(VncProfile {
        enabled: true,
        ..VncProfile::default()
    });
    let source = serde_json::to_string(&config).unwrap();
    let (_fixture, root, _) = fixture(&source);
    assert!(inspect_first_protection(&root, &config).is_ok());
}

#[test]
fn first_use_preserves_device_docker_and_remote_command_records() {
    let source = r#"{"servers":[],"ssh_hosts":[{"id":"h","name":"fixture","host":"fixture.invalid"}],"adb_devices":[{"id":"device","name":"fixture","serial":"not-a-device"}],"docker_sudo_hosts":["fixture-binding"],"saved_commands":[{"id":"c","name":"fixture","command":"not executed","host_id":"h"}]}"#;
    let (_fixture, root, path) = fixture(source);
    let cfg = live_config(source);
    let stamp = inspect_first_protection(&root, &cfg).unwrap();
    let (_, preview, _) = review_first_protection(root, &stamp).unwrap();
    assert_eq!(preview.adb_devices, 1);
    assert_eq!(preview.saved_commands, 1);
    assert_eq!(fs::read(path).unwrap(), source.as_bytes());
}
