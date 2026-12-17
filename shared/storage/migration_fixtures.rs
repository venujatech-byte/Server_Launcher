//! Synthetic admission and exact-byte archival proof; no active profile.

use super::{
    admission::{preserves_source, INVALID, LOSSY, SECRETS},
    prepare_credential_free_settings, PortableBackup,
};
use launcher_core::vault::Vault;

const COMPLETE: &[u8] = br#"{
    "servers":[{"key":"svc","name":"fixture","command":"unused","env":{"A":"fixture"},
        "headers":{"Accept":"application/json"},"future_server":{"items":[1,null,"x"]}}],
    "ssh_hosts":[{"id":"host","name":"fixture","host":"host.example.invalid","key_path":"/synthetic/no-key",
        "use_agent":false,"strict_host_key":true,"rdp":{"enabled":true},"vnc":{"enabled":false}}],
    "scripts":[{"id":"script","name":"fixture","script":"unused","host_id":"host"}],
    "ssh_idle":{"minutes":17},
    "remote_desktop":{"future_viewer":{"flag":true}},
    "theme":"dark","future_launcher":{"revisions":[1,2]}
}"#;

#[test]
fn reviewed_credential_free_settings_round_trip_without_touching_legacy() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("fixture.json");
    let archive = dir.path().join("original.slarchive");
    let copy = dir.path().join("reviewed.slbackup");
    std::fs::write(&source, COMPLETE).unwrap();

    // The legacy archive preserves even formatting; the portable settings copy
    // preserves all supplied values and fills only missing typed defaults.
    let passphrase = "disposable migration fixture";
    Vault::archive_legacy(&source, &archive, passphrase, |bytes| {
        prepare_credential_free_settings(bytes).map(|_| ())
    })
    .unwrap();
    let original = Vault::open(&archive)
        .unwrap()
        .unlock(passphrase)
        .unwrap()
        .read()
        .unwrap();
    assert_eq!(original.as_slice(), COMPLETE);

    let portable = prepare_credential_free_settings(COMPLETE).unwrap();
    Vault::create(&copy, passphrase, &portable).unwrap();
    let decrypted = Vault::open(&copy)
        .unwrap()
        .unlock(passphrase)
        .unwrap()
        .read()
        .unwrap();
    assert_eq!(decrypted.as_slice(), portable.as_slice());
    let restored = PortableBackup::from_bytes(&decrypted).unwrap();
    let restored_config = serde_json::to_value(&restored.config).unwrap();
    assert!(preserves_source(
        &serde_json::from_slice(COMPLETE).unwrap(),
        &restored_config
    ));
    let validated = prepare_credential_free_settings(COMPLETE).unwrap();
    assert_eq!(validated, portable);
    assert_eq!(restored.credentials.len(), 1);
    let secrets = &restored.credentials["host"];
    assert!(secrets.ssh.is_empty() && secrets.rdp.is_empty() && secrets.vnc.is_empty());
    assert_eq!(std::fs::read(&source).unwrap(), COMPLETE);
    assert!(!dir.path().join(".launcher-vault").exists());
}

#[test]
fn ambiguous_or_lossy_settings_leave_no_archive_and_keep_the_exact_source() {
    let cases = [
        (
            r#"{"servers":[],"ssh_hosts":[{"id":"a","name":"a","host":"h","vnc":{"password":"fixture-only"}}]}"#,
            SECRETS,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[{"id":"a","name":"a","host":"h","credential_ref":null}]}"#,
            SECRETS,
        ),
        (r#"{"servers":[],"ssh_hosts":null}"#, INVALID),
        (r#"{"servers":[],"ssh_hosts":[],"servers":[]}"#, INVALID),
        (
            r#"{"servers":[],"ssh_hosts":[],"future":{"same":1,"\u0073ame":2}}"#,
            INVALID,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[],"future":9007199254740992.123}"#,
            INVALID,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[],"future":18446744073709551616}"#,
            INVALID,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[],"ssh_idle":{"future_mode":"never-drop"}}"#,
            LOSSY,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[],"logs":{"future":[1]}}"#,
            LOSSY,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[],"scripts":[{"id":"s","name":"n","script":"unused","future":false}]}"#,
            LOSSY,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[{"id":"a","name":"a","host":"h","rdp":{"drives":[{"path":"/fixture","future":1}]}}]}"#,
            LOSSY,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[{"id":"a","name":"a","host":"h","rdp":{"password":"fixture-only"}}]}"#,
            SECRETS,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[{"id":"a","name":"a","host":"h","password":"fixture-only"}]}"#,
            SECRETS,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[{"id":"a","name":"a","host":"h","credential_ref":"fixture-only"}]}"#,
            SECRETS,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[{"id":"a","name":"a","host":"h","rdp":{"credential_ref":"fixture-only"}}]}"#,
            SECRETS,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[{"id":"a","name":"a","host":"h","vnc":{"credential_ref":"fixture-only"}}]}"#,
            SECRETS,
        ),
    ];
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("fixture.json");
    let archive = dir.path().join("refused.slarchive");
    for (raw, reason) in cases {
        std::fs::write(&source, raw).unwrap();
        let error = Vault::archive_legacy(&source, &archive, "not used", |bytes| {
            prepare_credential_free_settings(bytes).map(|_| ())
        })
        .unwrap_err();
        assert_eq!(error, reason);
        assert_eq!(std::fs::read(&source).unwrap(), raw.as_bytes());
        assert!(!archive.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

// Exercise the same pure load/save projection used by both actual LauncherApp
// constructors and their shared snapshot writer, without constructing either.
#[test]
fn admitted_theme_and_journal_are_stable_across_runtime_load_and_save() {
    use super::runtime_settings::RuntimeSettings;

    for (source, expected_theme, expected_interval) in [
        (
            br#"{"servers":[],"ssh_hosts":[],"future":{"keep":true}}"#.as_slice(),
            "dark",
            0,
        ),
        (
            br#"{"servers":[],"ssh_hosts":[],"theme":"gtk4","journal_refresh_interval":17}"#
                .as_slice(),
            "gtk4",
            17,
        ),
    ] {
        let original = source.to_vec();
        let portable = prepare_credential_free_settings(source).unwrap();
        let mut decoded = PortableBackup::from_bytes(&portable).unwrap();
        assert_eq!(decoded.config.theme.as_deref(), Some(expected_theme));
        assert_eq!(
            decoded.config.journal_refresh_interval,
            Some(expected_interval)
        );
        (
            decoded.config.theme,
            decoded.config.journal_refresh_interval,
        ) = RuntimeSettings::load(&decoded.config).saved_fields();
        assert_eq!(super::admission::encode(&decoded).unwrap(), portable);
        assert_eq!(source, original);
    }
}

#[test]
fn explicit_settings_that_the_runtime_would_rewrite_are_refused() {
    use super::admission::RUNTIME_CHANGE;

    for source in [
        br#"{"servers":[],"ssh_hosts":[],"theme":"midnight"}"#.as_slice(),
        br#"{"servers":[],"ssh_hosts":[],"theme":"no-longer-known"}"#.as_slice(),
        br#"{"servers":[],"ssh_hosts":[],"theme":null}"#.as_slice(),
        br#"{"servers":[],"ssh_hosts":[],"journal_refresh_interval":null}"#.as_slice(),
    ] {
        let original = source.to_vec();
        assert_eq!(
            prepare_credential_free_settings(source).unwrap_err(),
            RUNTIME_CHANGE
        );
        assert_eq!(source, original);
    }
}
