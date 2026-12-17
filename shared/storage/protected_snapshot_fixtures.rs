use super::{active_for_save, Fixture, PHRASE, VALID};
use launcher_core::vault::{profile::ProtectedSnapshotOutcome::*, Vault};
use std::{
    fs,
    os::unix::fs::{symlink, DirBuilderExt},
};

#[test]
fn snapshot_authenticates_previous_dto_and_throttle_does_not_prune_any_files() {
    let fixture = Fixture::new(VALID);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let history = fixture.stage().join("automatic-backups");
    fs::DirBuilder::new().mode(0o700).create(&history).unwrap();
    let manual = history.join("auto-v1-AAAAAAAAAAAAAAAAAAAAAA-AAAAAAAAAAAAAAAAAAAAAA.slvault");
    fs::copy(fixture.active(), &manual).unwrap();
    let before = fs::read(&manual).unwrap();
    let mut startup = active_for_save(&fixture, PHRASE);
    let mut candidate = startup.config().unwrap().clone();
    candidate.theme = Some("dark".into());
    startup.save(&candidate).unwrap();
    assert_eq!(startup.last_snapshot_outcome(), Written);
    let managed: Vec<_> = fs::read_dir(&history)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| *path != manual)
        .collect();
    assert_eq!(managed.len(), 1);
    assert!(managed[0]
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("auto-v1-"));
    let authenticated = Vault::open(&managed[0])
        .unwrap()
        .unlock(PHRASE)
        .unwrap()
        .read()
        .unwrap();
    assert_eq!(
        super::super::cold_startup::admitted_config(&authenticated)
            .unwrap()
            .theme
            .as_deref(),
        Some("gtk4")
    );
    candidate.theme = Some("light".into());
    startup.save(&candidate).unwrap();
    assert_eq!(startup.last_snapshot_outcome(), NotDue);
    assert_eq!(fs::read_dir(&history).unwrap().count(), 2);
    assert_eq!(fs::read(&manual).unwrap(), before);
    assert_eq!(fs::read(&fixture.legacy()).unwrap(), VALID);
}

#[test]
fn unresolved_snapshot_stage_never_changes_or_throttles_the_acknowledged_primary() {
    let fixture = Fixture::new(VALID);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let history = fixture.stage().join("automatic-backups");
    fs::DirBuilder::new().mode(0o700).create(&history).unwrap();
    let pending = history.join(".automatic-snapshot-pending");
    fs::write(&pending, b"synthetic interrupted stage").unwrap();
    let mut startup = active_for_save(&fixture, PHRASE);
    let mut candidate = startup.config().unwrap().clone();
    candidate.theme = Some("dark".into());
    startup.save(&candidate).unwrap();
    assert_eq!(startup.last_snapshot_outcome(), Unconfirmed);
    assert_eq!(startup.config().unwrap().theme.as_deref(), Some("dark"));
    assert_eq!(fs::read(&pending).unwrap(), b"synthetic interrupted stage");
    let kept = fixture.stage().join("preserved-interrupted-fixture");
    fs::rename(&pending, kept).unwrap();
    candidate.theme = Some("light".into());
    startup.save(&candidate).unwrap();
    assert_eq!(startup.last_snapshot_outcome(), Written);
    assert_eq!(startup.config().unwrap().theme.as_deref(), Some("light"));
    assert_eq!(fs::read_dir(&history).unwrap().count(), 1);
}

#[test]
fn unsafe_history_never_follows_link_and_pending_primary_never_creates_history() {
    let fixture = Fixture::new(VALID);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let history = fixture.stage().join("automatic-backups");
    let outside = tempfile::tempdir().unwrap();
    symlink(outside.path(), &history).unwrap();
    let mut startup = active_for_save(&fixture, PHRASE);
    let mut candidate = startup.config().unwrap().clone();
    candidate.theme = Some("dark".into());
    startup.save(&candidate).unwrap();
    assert_eq!(startup.last_snapshot_outcome(), Unconfirmed);
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    fs::remove_file(&history).unwrap();
    let blocker = fixture.stage().join(".settings-save-pending");
    fs::write(&blocker, b"synthetic uncertain primary").unwrap();
    candidate.theme = Some("light".into());
    assert!(startup.save(&candidate).is_err());
    assert!(startup.config().is_none());
    assert!(!history.exists());
    assert_eq!(fs::read(&blocker).unwrap(), b"synthetic uncertain primary");
    assert_eq!(
        active_for_save(&fixture, PHRASE)
            .config()
            .unwrap()
            .theme
            .as_deref(),
        Some("dark")
    );
}

#[test]
fn protected_export_uses_last_acknowledged_generation_without_legacy_fallback() {
    const EXPORT: &str = "independent portable backup fixture";
    let f = Fixture::new(VALID);
    f.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut active = active_for_save(&f, PHRASE);
    let mut candidate = active.config().unwrap().clone();
    candidate.theme = Some("light".into());
    active.save(&candidate).unwrap();
    let manual = f.profile().join("saved.slbackup");
    active.export_saved_backup(&manual, EXPORT).unwrap();
    let input = Vault::open(&manual).unwrap().unlock(EXPORT).unwrap().read().unwrap();
    let saved = super::super::cold_startup::admitted_config(&input).unwrap();
    assert_eq!(saved.theme.as_deref(), Some("light"));
    assert!(Vault::open(&manual).unwrap().unlock(PHRASE).is_err());
    let original = fs::read(&manual).unwrap();
    assert!(active.export_saved_backup(&manual, EXPORT).is_err());
    assert_eq!(fs::read(&manual).unwrap(), original);

    let stale = f.profile().join("stale.slbackup");
    let previous = f.stage().join("moved.slvault");
    fs::rename(f.active(), &previous).unwrap();
    fs::copy(&previous, f.active()).unwrap();
    assert!(active.export_saved_backup(&stale, EXPORT).is_err());
    assert!(!stale.exists());
    assert_eq!(fs::read(f.legacy()).unwrap(), VALID);
}
