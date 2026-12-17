//! Disposable checks for owner authority, executed through the real writer.
use super::super::{
    active_payload::{self, LocalAuthority},
    admission, prepare_credential_free_settings,
    protected_restore::{ProtectedRestoreReview, RestoreOperation},
    PortableBackup,
};
use super::{active_for_save, Fixture, PHRASE, VALID};
use launcher_core::vault::{profile::ProtectedSnapshotOutcome, Vault};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    path::Path,
};
use zeroize::Zeroizing;

const EXTERNAL: &str = "synthetic independent archive password";
const NEW_FACTOR: &str = "synthetic changed vault password";
const INCOMING: &[u8] = br#"{"servers":[{"key":"imported","name":"Imported","command":"fixture"}],"ssh_hosts":[],"authority":{"rdp_pins":{"untrusted":"opaque settings marker"}}}"#;

fn authority(pin: char) -> LocalAuthority {
    serde_json::from_value(json!({
        "rdp_pins": { ("0123456789abcdef".repeat(4)): pin.to_string().repeat(64) },
    }))
    .unwrap()
}

fn active_bytes(settings: &[u8], pin: char) -> Zeroizing<Vec<u8>> {
    let backup = admission::admit_for_runtime(settings).unwrap();
    active_payload::encode(&backup, &authority(pin)).unwrap()
}

fn load(path: &Path, password: &str) -> Zeroizing<Vec<u8>> {
    Vault::open(path)
        .unwrap()
        .unlock(password)
        .unwrap()
        .read()
        .unwrap()
}

fn require_pin(payload: &[u8], pin: char) {
    assert!(active_payload::decode(payload).unwrap().authority == authority(pin));
}

fn seed(fixture: &Fixture, settings: &[u8], pin: char) {
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let (_, storage) = active_for_save(fixture, PHRASE).into_parts().unwrap();
    drop(storage.save(&active_bytes(settings, pin)).unwrap());
}

#[test]
fn v1_bytes_are_unchanged_and_private_v2_never_parses_as_portable() {
    let v1 = prepare_credential_free_settings(VALID).unwrap();
    let decoded = active_payload::decode(&v1).unwrap();
    assert!(decoded.authority == LocalAuthority::default());
    assert_eq!(
        active_payload::encode(&decoded.settings, &decoded.authority).unwrap(),
        v1
    );
    let v2 = active_bytes(VALID, 'a');
    require_pin(&v2, 'a');
    assert!(PortableBackup::from_bytes(&v2).is_err());
    let text = std::str::from_utf8(&v2).unwrap();
    let invalid_pin = text.replace(&"a".repeat(64), &"g".repeat(64));
    let upper_pin = text.replace(&"a".repeat(64), &"A".repeat(64));
    let unexpected_field = text.replacen(r#""rdp_pins":"#, r#""ignored":false,"rdp_pins":"#, 1);
    let digest = "0123456789abcdef".repeat(4);
    let duplicate = text.replacen(
        &format!(r#""{digest}":"#),
        &format!(r#""{digest}":"{}","{digest}":"#, "b".repeat(64)),
        1,
    );
    let another_version = text.replacen("SLA2", "SLA3", 1);
    for invalid in [
        invalid_pin,
        upper_pin,
        unexpected_field,
        duplicate,
        another_version,
    ] {
        assert!(active_payload::decode(invalid.as_bytes()).is_err());
    }
}

#[test]
fn active_settings_and_password_edits_retain_pins_but_portable_export_has_none() {
    let f = Fixture::new(VALID);
    seed(&f, VALID, 'a');
    let mut active = active_for_save(&f, PHRASE);
    let mut edit = active.config().unwrap().clone();
    edit.theme = Some("dracula".into());
    assert!(!active.can_close(f.root.path(), &edit));
    active.save(&edit).unwrap();
    assert!(active.can_close(f.root.path(), &edit));
    let before = load(&f.active(), PHRASE);
    require_pin(&before, 'a');
    let secret = "a".repeat(64);
    assert!(!fs::read(f.active())
        .unwrap()
        .windows(64)
        .any(|w| w == secret.as_bytes()));
    let export = f.profile().join("portable.slbackup");
    active.export_saved_backup(&export, EXTERNAL).unwrap();
    let exported = load(&export, EXTERNAL);
    assert!(!exported.windows(64).any(|w| w == secret.as_bytes()));
    assert_eq!(
        PortableBackup::from_bytes(&exported)
            .unwrap()
            .config
            .theme
            .as_deref(),
        Some("dracula")
    );
    let mut worker = active.take_for_key_change().unwrap();
    assert!(active.config().is_none());
    worker
        .change_password(f.root.path(), PHRASE, NEW_FACTOR)
        .unwrap();
    assert_eq!(load(&f.active(), NEW_FACTOR), before);
    assert!(Vault::open(&f.active()).unwrap().unlock(PHRASE).is_err());
    drop(worker);
    assert!(active_for_save(&f, NEW_FACTOR).can_close(f.root.path(), &edit));
}

#[test]
fn portable_replace_preserves_owner_pins_and_cannot_import_a_private_envelope() {
    let f = Fixture::new(VALID);
    seed(&f, VALID, 'a');
    let old_encrypted = fs::read(f.active()).unwrap();
    let private = f.profile().join("private-external.slbackup");
    Vault::create(&private, EXTERNAL, &active_bytes(INCOMING, 'b')).unwrap();
    assert!(ProtectedRestoreReview::stage(
        active_for_save(&f, PHRASE),
        File::open(private).unwrap(),
        EXTERNAL,
        RestoreOperation::Replace,
    )
    .is_err());
    assert_eq!(fs::read(f.active()).unwrap(), old_encrypted);

    let portable = f.profile().join("portable-external.slbackup");
    Vault::create(
        &portable,
        EXTERNAL,
        &prepare_credential_free_settings(INCOMING).unwrap(),
    )
    .unwrap();
    let review = ProtectedRestoreReview::stage(
        active_for_save(&f, PHRASE),
        File::open(portable).unwrap(),
        EXTERNAL,
        RestoreOperation::Replace,
    )
    .unwrap();
    let (after, rollback) = review.confirm(RestoreOperation::Replace, [7; 16]).unwrap();
    assert_eq!(after.config().unwrap().servers[0].key, "imported");
    assert_eq!(
        fs::read(f.stage().join(rollback.file_name().to_str().unwrap())).unwrap(),
        old_encrypted
    );
    let payload = load(&f.active(), PHRASE);
    require_pin(&payload, 'a');
    let decoded = active_payload::decode(&payload).unwrap();
    let cfg = serde_json::to_value(&decoded.settings.config).unwrap();
    // Preserve unknown settings without interpreting them as trusted authority.
    assert_eq!(
        cfg.pointer("/authority/rdp_pins/untrusted")
            .and_then(Value::as_str),
        Some("opaque settings marker")
    );
}

#[test]
fn same_vault_managed_replace_restores_settings_without_reviving_old_authority() {
    let f = Fixture::new(VALID);
    seed(&f, VALID, 'a');
    let (_, storage) = active_for_save(&f, PHRASE).into_parts().unwrap();
    let (storage, outcome) = storage
        .save_with_snapshot(&active_bytes(INCOMING, 'b'))
        .unwrap();
    assert_eq!(outcome, ProtectedSnapshotOutcome::Written);
    drop(storage);
    let history = fs::read_dir(f.stage().join("automatic-backups"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let old_history = fs::read(&history).unwrap();
    require_pin(&load(&history, PHRASE), 'a');
    let current_encrypted = fs::read(f.active()).unwrap();
    let destination = active_for_save(&f, PHRASE);
    let selected = destination.automatic_snapshots().unwrap().pop().unwrap();
    let review = ProtectedRestoreReview::stage_automatic_recoverable(
        destination,
        &selected,
        RestoreOperation::Replace,
    )
    .map_err(|(_, error)| error)
    .unwrap();
    let (after, rollback) = review.confirm(RestoreOperation::Replace, [8; 16]).unwrap();
    assert!(after.config().unwrap().servers.is_empty());
    require_pin(&load(&f.active(), PHRASE), 'b');
    assert_eq!(
        fs::read(f.stage().join(rollback.file_name().to_str().unwrap())).unwrap(),
        current_encrypted
    );
    assert_eq!(fs::read(history).unwrap(), old_history);
}
