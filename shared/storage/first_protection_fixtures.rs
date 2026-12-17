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
    let (_review, _) = review_first_protection(root, &stamp).unwrap();
    assert_eq!(fs::read(&path).unwrap(), source.as_bytes());
}

#[test]
fn first_use_refuses_local_autostart_or_remote_dependencies_not_just_credentials() {
    for (setting, diagnostic) in [
        (r#""app_autostart":true"#, "automatic startup"),
        (
            r#""adb_devices":[{"id":"device","name":"fixture","serial":"not-a-device"}]"#,
            "local profiles only",
        ),
        (
            r#""scripts":[{"id":"s","name":"fixture","script":"not executed","autostart":true}]"#,
            "automatic startup",
        ),
        (
            r#""saved_commands":[{"id":"c","name":"fixture","command":"not executed","host_id":"absent"}]"#,
            "local profiles only",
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
        ("", "local profiles only"),
        (
            r#","credential_ref":"fixture-never-lookup""#,
            "saved credentials",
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
