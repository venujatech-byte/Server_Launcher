//! Execute the actual F912 writer through cold review on disposable profiles.
use super::super::{
    cold_startup::RestoreWriteFailure,
    prepare_credential_free_settings,
    protected_restore::{ProtectedRestoreReview, RestoreOperation},
};
use super::{active_for_save, Fixture, PHRASE, VALID, WRONG};
use launcher_core::vault::{
    profile::{ProtectedRestoreSource, ProtectedSnapshotOutcome},
    KeyChangeOutcome, Vault,
};
use std::{
    fs::{self, File, FileTimes},
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

const SOURCE_PHRASE: &str = "synthetic selected backup factor";
const INCOMING: &[u8] =
    br#"{"servers":[{"key":"new","name":"New","command":"unused"}],"ssh_hosts":[]}"#;
const COLLISION: &str = "pre-restore-AAAAAAAAAAAAAAAAAAAAAA.slvault";
const NEW_FACTOR: &str = "rotated disposable profile factor";

fn backup(fixture: &Fixture, name: &str, data: &[u8]) -> PathBuf {
    let path = fixture.profile().join(name);
    Vault::create(&path, SOURCE_PHRASE, data).unwrap();
    path
}

fn load(path: &Path, passphrase: &str) -> zeroize::Zeroizing<Vec<u8>> {
    Vault::open(path)
        .unwrap()
        .unlock(passphrase)
        .unwrap()
        .read()
        .unwrap()
}

fn pristine(fixture: &Fixture, before: &[u8]) {
    assert_eq!(fs::read(fixture.active()).unwrap(), before);
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
    assert!(!fixture.stage().join(".settings-save-pending").exists());
}

#[test]
fn both_confirmed_operations_have_an_independent_durable_rollback() {
    for operation in [RestoreOperation::MergeServers, RestoreOperation::Replace] {
        let f = Fixture::new(VALID);
        f.promote_fixture(PHRASE, PHRASE).unwrap();
        let before = fs::read(f.active()).unwrap();
        let input = backup(
            &f,
            "selected.slbackup",
            &prepare_credential_free_settings(INCOMING).unwrap(),
        );
        let source = fs::read(&input).unwrap();
        let review = ProtectedRestoreReview::stage(
            active_for_save(&f, PHRASE),
            File::open(&input).unwrap(),
            SOURCE_PHRASE,
            operation,
        )
        .unwrap();
        assert_eq!(review.preview().operation, operation);
        assert_eq!(
            (
                review.preview().current.servers,
                review.preview().incoming.servers,
                review.preview().result.servers
            ),
            (0, 1, 1)
        );
        pristine(&f, &before);
        assert!(!f.stage().join(COLLISION).exists());

        let (session, rollback) = review.confirm(operation, [0; 16]).unwrap();
        let path = f.stage().join(rollback.file_name().to_str().unwrap());
        assert_eq!(path.file_name().unwrap(), COLLISION);
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(
            load(&path, PHRASE),
            prepare_credential_free_settings(VALID).unwrap()
        );
        let config = session.config().unwrap();
        assert_eq!(config.servers[0].key, "new");
        let expected_hosts = usize::from(operation == RestoreOperation::MergeServers);
        assert_eq!(config.ssh_hosts.len(), expected_hosts);
        drop(session);
        let reopened = active_for_save(&f, PHRASE);
        assert_eq!(reopened.config().unwrap().ssh_hosts.len(), expected_hosts);
        assert_eq!(reopened.config().unwrap().servers[0].key, "new");
        assert_eq!(fs::read(&input).unwrap(), source);
        assert_eq!(fs::read(f.legacy()).unwrap(), VALID);
        assert!(!f.stage().join(".settings-save-pending").exists());
    }
}

#[test]
fn wrong_factor_lossy_schema_credentials_and_merge_policy_never_prepare_rollback() {
    let f = Fixture::new(VALID);
    f.promote_fixture(PHRASE, PHRASE).unwrap();
    let before = fs::read(f.active()).unwrap();
    let valid = prepare_credential_free_settings(INCOMING).unwrap();
    let selected = backup(&f, "legitimate.slbackup", &valid);
    let lossy = backup(&f, "lossy.slbackup", br#"{"backup_version":1,"config":{"servers":[],"ssh_hosts":[],"ssh_idle":{"unknown":true}},"credentials":{}}"#);
    let credentials = backup(&f, "credentials.slbackup", br#"{"backup_version":1,"config":{"servers":[{"key":"add","name":"No","command":"unused"}],"ssh_hosts":[{"id":"synthetic","name":"fixture","host":"offline.invalid"}]},"credentials":{"different-host":{"ssh":"synthetic authentication","rdp":"","vnc":""}}}"#);
    let duplicates = backup(&f, "dupe.slbackup", br#"{"backup_version":1,"config":{"servers":[
        {"key":"same","name":"Old","command":"a"},{"key":"same","name":"New","command":"b"}
    ],"ssh_hosts":[]},"credentials":{}}"#);
    let settings = backup(
        &f,
        "other-settings.slbackup",
        &prepare_credential_free_settings(VALID).unwrap(),
    );
    for (path, factor, operation) in [
        (selected, WRONG, RestoreOperation::Replace),
        (lossy, SOURCE_PHRASE, RestoreOperation::Replace),
        (credentials.clone(), SOURCE_PHRASE, RestoreOperation::Replace),
        (credentials, SOURCE_PHRASE, RestoreOperation::MergeServers),
        (duplicates, SOURCE_PHRASE, RestoreOperation::MergeServers),
        (settings, SOURCE_PHRASE, RestoreOperation::MergeServers),
    ] {
        let source = fs::read(&path).unwrap();
        assert!(ProtectedRestoreReview::stage(
            active_for_save(&f, PHRASE),
            File::open(&path).unwrap(),
            factor,
            operation
        )
        .is_err());
        assert_eq!(fs::read(path).unwrap(), source);
        pristine(&f, &before);
        assert!(!f.stage().join(COLLISION).exists());
    }
}

#[test]
fn portable_replace_restores_password_inside_the_vault() {
    let f = Fixture::new(VALID);
    f.promote_fixture(PHRASE, PHRASE).unwrap();
    let input = backup(&f, "credentials.slbackup", br#"{"backup_version":1,"config":{"servers":[],"ssh_hosts":[{"id":"synthetic","name":"fixture","host":"offline.invalid"}]},"credentials":{"synthetic":{"ssh":"synthetic authentication","rdp":"","vnc":""}}}"#);
    let review = ProtectedRestoreReview::stage(active_for_save(&f, PHRASE), File::open(input).unwrap(), SOURCE_PHRASE, RestoreOperation::Replace).unwrap();
    let (owner, _) = review.confirm(RestoreOperation::Replace, [0; 16]).unwrap();
    assert!(owner.config().unwrap().ssh_hosts[0].credential_ref.is_some());
    drop(owner);
    let data = load(&f.active(), PHRASE);
    let decoded = super::super::active_payload::decode(&data).unwrap();
    assert_eq!(decoded.settings.credentials["synthetic"].ssh, "synthetic authentication");
}

#[test]
fn stale_source_destination_wrong_operation_or_collision_leave_exact_bytes() {
    let f = Fixture::new(VALID);
    f.promote_fixture(PHRASE, PHRASE).unwrap();
    let before = fs::read(f.active()).unwrap();
    let input = backup(
        &f,
        "selected.slbackup",
        &prepare_credential_free_settings(INCOMING).unwrap(),
    );
    let source = fs::read(&input).unwrap();
    let begin = || {
        ProtectedRestoreReview::stage(
            active_for_save(&f, PHRASE),
            File::open(&input).unwrap(),
            SOURCE_PHRASE,
            RestoreOperation::Replace,
        )
        .unwrap()
    };
    let assert_refused = |review: ProtectedRestoreReview, op| {
        assert!(matches!(
            review.confirm(op, [0; 16]),
            Err(RestoreWriteFailure::Refused(_))
        ));
        assert_eq!(fs::read(&input).unwrap(), source);
        pristine(&f, &before);
    };
    let mark_stale = |path: &Path| {
        File::open(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(1)))
            .unwrap()
    };

    assert_refused(begin(), RestoreOperation::MergeServers);
    let self_source = ProtectedRestoreReview::stage(
        active_for_save(&f, PHRASE),
        File::open(f.active()).unwrap(),
        PHRASE,
        RestoreOperation::Replace,
    )
    .unwrap();
    assert_refused(self_source, RestoreOperation::Replace);
    assert!(!f.stage().join(COLLISION).exists());
    let stale_source = begin();
    mark_stale(&input);
    assert_refused(stale_source, RestoreOperation::Replace);
    let stale_destination = begin();
    mark_stale(&f.active());
    assert_refused(stale_destination, RestoreOperation::Replace);
    assert!(!f.stage().join(COLLISION).exists());
    // Existing unrelated material is neither followed nor overwritten.
    let collision = f.stage().join(COLLISION);
    fs::write(&collision, b"occupied fixture").unwrap();
    assert_refused(begin(), RestoreOperation::Replace);
    assert_eq!(fs::read(collision).unwrap(), b"occupied fixture");
}

#[test]
fn a_verified_rollback_survives_a_later_failed_exchange_preflight() {
    let f = Fixture::new(VALID);
    f.promote_fixture(PHRASE, PHRASE).unwrap();
    let before = fs::read(f.active()).unwrap();
    let input = backup(
        &f,
        "selected.slbackup",
        &prepare_credential_free_settings(INCOMING).unwrap(),
    );
    let source =
        ProtectedRestoreSource::authenticate(File::open(&input).unwrap(), SOURCE_PHRASE).unwrap();
    let (_, session) = active_for_save(&f, PHRASE).into_parts().unwrap();
    let rollback = session.prepare_restore_rollback(&source, [0; 16]).unwrap();
    let pending = f.stage().join(".settings-save-pending");
    fs::write(&pending, b"independently observed preserved evidence").unwrap();
    assert!(session
        .restore_with_rollback(source.recheck().unwrap(), &source, &rollback)
        .is_err());
    assert_eq!(fs::read(f.active()).unwrap(), before);
    assert_eq!(
        fs::read(f.stage().join(rollback.file_name().to_str().unwrap())).unwrap(),
        before
    );
    assert_eq!(
        load(&f.stage().join(COLLISION), PHRASE),
        prepare_credential_free_settings(VALID).unwrap()
    );
    assert_eq!(
        fs::read(pending).unwrap(),
        b"independently observed preserved evidence"
    );
}

fn automatic_fixture() -> (Fixture, PathBuf, Vec<u8>) {
    let f = Fixture::new(INCOMING);
    f.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut startup = active_for_save(&f, PHRASE);
    let destination = super::super::cold_startup::admitted_config(
        &prepare_credential_free_settings(VALID).unwrap(),
    ).unwrap();
    startup.save(&destination).unwrap();
    assert_eq!(startup.last_snapshot_outcome(), ProtectedSnapshotOutcome::Written);
    drop(startup);
    let mut files = fs::read_dir(f.stage().join("automatic-backups")).unwrap();
    let source = files.next().unwrap().unwrap().path();
    assert!(files.next().is_none());

    // Only test setup, no app key-change route. The old copy is kept intact;
    // prove independent password auth cannot open it using the updated factor.
    let exact_source = fs::read(&source).unwrap();
    let changed = Vault::open(&f.active()).unwrap().unlock(PHRASE).unwrap()
        .change_password(PHRASE, NEW_FACTOR);
    assert!(matches!(&changed, KeyChangeOutcome::Changed(_)));
    drop(changed);
    assert!(Vault::open(&source).unwrap().unlock(NEW_FACTOR).is_err());
    assert_eq!(load(&source, PHRASE), prepare_credential_free_settings(INCOMING).unwrap());
    assert_eq!(fs::read(&source).unwrap(), exact_source);
    let before = fs::read(f.active()).unwrap();
    (f, source, before)
}

#[test]
fn managed_review_rejects_rebound_source_or_stale_destination_before_rollback() {
    let (f, source, before) = automatic_fixture();
    let start = || {
        let destination = active_for_save(&f, NEW_FACTOR);
        let selection = destination.automatic_snapshots().unwrap().pop().unwrap();
        ProtectedRestoreReview::stage_automatic_recoverable(
            destination,
            &selection,
            RestoreOperation::MergeServers,
        ).unwrap_or_else(|(_, error)| panic!("missing automatic backup review: {error}"))
    };
    let reviewed = start();
    let renamed = source.with_file_name("displaced-synthetic.slvault");
    fs::rename(&source, &renamed).unwrap();
    fs::copy(&renamed, &source).unwrap();
    assert!(matches!(reviewed.confirm(RestoreOperation::MergeServers, [0; 16]),
        Err(RestoreWriteFailure::Refused(_))));
    assert!(!f.stage().join(COLLISION).exists());

    let reviewed = start();
    File::open(f.active()).unwrap()
        .set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(2))).unwrap();
    assert!(matches!(reviewed.confirm(RestoreOperation::MergeServers, [0; 16]),
        Err(RestoreWriteFailure::Refused(_))));
    assert_eq!(fs::read(f.active()).unwrap(), before);
    assert_eq!(fs::read(f.legacy()).unwrap(), INCOMING);
    assert_eq!(fs::read(&source).unwrap(), fs::read(&renamed).unwrap());
    assert!(!f.stage().join(COLLISION).exists());
    assert!(!f.stage().join(".settings-save-pending").exists());
}

use super::super::restore_panel as panel;

#[path = "protected_restore_ui_fixtures.rs"]
mod ui;
