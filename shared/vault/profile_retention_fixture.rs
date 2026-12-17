use super::*;
use crate::vault::{
    profile::{ColdProfile, ConfigRoot, ConfigRootResolution, ProtectedSnapshotOutcome::*},
    Vault,
};
use std::{
    fs::{self, FileTimes, OpenOptions},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

const FACTOR: &str = "protected retention fixture only";

fn fixture() -> (tempfile::TempDir, ProtectedProfileSession) {
    let root = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let profile = root.path().join("server-launcher");
    let vault = profile.join(".launcher-vault");
    for path in [&profile, &vault] {
        fs::DirBuilder::new().mode(0o700).create(path).unwrap();
    }
    Vault::create(&vault.join("settings.slvault"), FACTOR, &[0]).unwrap();
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(vault.join("active.v1"))
        .unwrap();
    let (session, bytes) = reopen(root.path());
    assert_eq!(bytes.as_slice(), &[0]);
    (root, session)
}

fn reopen(root: &Path) -> (ProtectedProfileSession, Zeroizing<Vec<u8>>) {
    let ConfigRootResolution::Resolved(root) =
        ConfigRoot::resolve(Some(root.as_os_str()), None).unwrap()
    else {
        panic!("expected fixture root");
    };
    let ColdProfile::Protected(lease) = root.cold_profile().unwrap() else {
        panic!("expected fixture vault");
    };
    lease.unlock(FACTOR).unwrap()
}

fn history(root: &Path) -> PathBuf {
    root.join("server-launcher/.launcher-vault/automatic-backups")
}

fn relative(path: &Path, name: &CStr) -> PathBuf {
    path.join(OsStr::from_bytes(name.to_bytes()))
}

fn publish(session: ProtectedProfileSession, n: u8) -> (ProtectedProfileSession, Published) {
    let previous = session.current_envelope().unwrap();
    let session = session.save(&[n]).unwrap();
    let snapshot = session.write_snapshot(previous).unwrap();
    snapshot
        .file
        .set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(n.into())))
        .unwrap();
    (session, snapshot)
}

fn fill(
    mut session: ProtectedProfileSession,
    count: u8,
) -> (ProtectedProfileSession, Vec<Published>) {
    let mut snapshots = Vec::new();
    for n in 10..(10 + count) {
        let (next, snapshot) = publish(session, n);
        session = next;
        snapshots.push(snapshot);
    }
    (session, snapshots)
}

#[test]
fn keep_ten_authenticated_copies_and_current_even_if_clock_moves_back() {
    let (root, session) = fixture();
    let (session, copies) = fill(session, 11);
    let current = copies.last().unwrap();
    current
        .file
        .set_times(FileTimes::new().set_modified(UNIX_EPOCH))
        .unwrap();
    let history = history(root.path());
    let unrelated = history.join(
        ManagedSnapshot {
            owner: current.managed.owner,
            id: [0; 16],
        }
        .filename(),
    );
    let renamed = history.join(
        ManagedSnapshot {
            owner: current.managed.owner,
            id: [1; 16],
        }
        .filename(),
    );
    let rollback = history
        .parent()
        .unwrap()
        .join("pre-restore-independent.slvault");
    let active = history.parent().unwrap().join("settings.slvault");
    fs::copy(&active, &unrelated).unwrap();
    fs::copy(&active, &rollback).unwrap();
    fs::copy(relative(&history, &current.component), &renamed).unwrap();
    let unrelated_bytes = fs::read(&unrelated).unwrap();
    let renamed_bytes = fs::read(&renamed).unwrap();
    let rollback_bytes = fs::read(&rollback).unwrap();

    session.trim_history(current, Limits::DEFAULT).unwrap();
    assert!(!relative(&history, &copies[0].component).exists());
    assert!(copies[1..]
        .iter()
        .all(|copy| relative(&history, &copy.component).exists()));
    assert_eq!(fs::read_dir(&history).unwrap().count(), 12);
    assert_eq!(fs::read(&unrelated).unwrap(), unrelated_bytes);
    assert_eq!(fs::read(&renamed).unwrap(), renamed_bytes);
    assert_eq!(fs::read(&rollback).unwrap(), rollback_bytes);
}

#[test]
fn entry_cap_byte_cap_pending_evidence_and_active_identity_failure_do_not_delete() {
    let (root, session) = fixture();
    let (session, copies) = fill(session, 11);
    let current = copies.last().unwrap();
    for limits in [
        Limits {
            entries: 10,
            ..Limits::DEFAULT
        },
        Limits {
            bytes: 1,
            ..Limits::DEFAULT
        },
    ] {
        assert!(session.trim_history(current, limits).is_err());
    }
    let history = history(root.path());
    let pending = relative(&history, STAGE);
    fs::write(&pending, b"synthetic interrupted snapshot").unwrap();
    assert!(session.trim_history(current, Limits::DEFAULT).is_err());
    fs::rename(
        &pending,
        history.parent().unwrap().join("saved-test-evidence"),
    )
    .unwrap();

    let active = history.parent().unwrap().join("settings.slvault");
    let previous = history.parent().unwrap().join("preserved-active-inode");
    fs::rename(&active, &previous).unwrap();
    fs::copy(&previous, &active).unwrap();
    assert!(session.trim_history(current, Limits::DEFAULT).is_err());
    assert!(copies
        .iter()
        .all(|copy| relative(&history, &copy.component).exists()));
}

#[test]
fn corrupted_authenticated_role_reports_incomplete_without_undoing_acknowledged_save() {
    let (root, session) = fixture();
    let (session, copies) = fill(session, 10);
    let history = history(root.path());
    let damaged = relative(&history, &copies[5].component);
    let mut bytes = fs::read(&damaged).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&damaged, &bytes).unwrap();

    let (session, outcome) = session.save_with_snapshot(&[99]).unwrap();
    assert_eq!(outcome, WrittenRotationIncomplete);
    assert_eq!(fs::read_dir(&history).unwrap().count(), 11);
    assert_eq!(fs::read(&damaged).unwrap(), bytes);
    assert!(copies
        .iter()
        .all(|copy| relative(&history, &copy.component).exists()));
    let (session, following) = session.save_with_snapshot(&[100]).unwrap();
    assert_eq!(following, NotDue);
    drop(session);
    assert_eq!(reopen(root.path()).1.as_slice(), &[100]);
}

#[test]
fn automatic_restore_source_checks_identity_authentication_and_destination() {
    let (root, session) = fixture();
    let (session, published) = publish(session, 10);
    let name = OsStr::from_bytes(published.component.to_bytes());
    let history = history(root.path());
    let selected = history.join(name);
    let original = fs::read(&selected).unwrap();
    let verified = session.authenticate_automatic_snapshot(name).unwrap();
    assert_eq!(verified.recheck().unwrap(), &[0]);
    assert!(session
        .authenticate_automatic_snapshot(OsStr::new("../settings.slvault"))
        .is_err());

    let (other, other_session) = fixture();
    assert!(other_session.prepare_restore_rollback(&verified, [0; 16]).is_err());
    assert!(!other.path().join("server-launcher/.launcher-vault")
        .join("pre-restore-AAAAAAAAAAAAAAAAAAAAAA.slvault").exists());

    let mut wrong_id = published.managed;
    wrong_id.id[0] ^= 1;
    let renamed = history.join(wrong_id.filename());
    fs::copy(&selected, &renamed).unwrap();
    assert!(session
        .authenticate_automatic_snapshot(renamed.file_name().unwrap())
        .is_err());

    let mut manual_id = published.managed;
    manual_id.id[0] ^= 2;
    let manual = history.join(manual_id.filename());
    let primary = history.parent().unwrap().join("settings.slvault");
    fs::copy(&primary, &manual).unwrap();
    assert!(session
        .authenticate_automatic_snapshot(manual.file_name().unwrap())
        .is_err());

    let stage = relative(&history, STAGE);
    fs::write(&stage, b"synthetic interrupted history save").unwrap();
    assert!(verified.recheck().is_err());
    assert!(session.authenticate_automatic_snapshot(name).is_err());
    assert_eq!(fs::read(&stage).unwrap(), b"synthetic interrupted history save");
    fs::remove_file(stage).unwrap();

    let current = fs::read(&primary).unwrap();
    let rollback = session.prepare_restore_rollback(&verified, [9; 16]).unwrap();
    let rollback_path = relative(history.parent().unwrap(), rollback.file_name());
    assert_eq!(fs::read(&rollback_path).unwrap(), current);

    let mut damaged = original.clone();
    *damaged.last_mut().unwrap() ^= 1;
    fs::write(&selected, &damaged).unwrap();
    assert!(verified.recheck().is_err());
    assert!(session.authenticate_automatic_snapshot(name).is_err());
    assert_eq!(fs::read(&selected).unwrap(), damaged);
    assert_eq!(fs::read(renamed).unwrap(), original);
    assert!(session.restore_with_rollback(&[99], &verified, &rollback).is_err());
    assert_eq!(fs::read(primary).unwrap(), current);
    assert_eq!(fs::read(rollback_path).unwrap(), current);
}

#[test]
fn backup_picker_lists_only_owned_copies_and_rejects_replaced_selections() {
    let (root, session) = fixture();
    let history = history(root.path());
    assert!(session.automatic_snapshots().unwrap().is_empty());
    assert!(!history.exists());
    let (session, copies) = fill(session, 2);
    let selected = relative(&history, &copies[1].component);
    let manual = history.join("my-settings.slvault");
    fs::copy(&selected, &manual).unwrap();
    let visible = session.automatic_snapshots().unwrap();
    assert_eq!(visible.len(), 2);
    assert!(visible[0].modified() > visible[1].modified());
    assert_eq!(visible[0].authenticate(&session).unwrap().recheck().unwrap(), &[10]);
    assert_eq!(visible[1].authenticate(&session).unwrap().recheck().unwrap(), &[0]);

    let moved = history.join("moved-copy.slvault");
    fs::rename(&selected, &moved).unwrap();
    fs::copy(&moved, &selected).unwrap();
    assert!(visible[0].authenticate(&session).is_err());
    let pending = relative(&history, STAGE);
    fs::write(&pending, b"unresolved").unwrap();
    assert!(session.automatic_snapshots().is_err());
    assert_eq!(fs::read(&pending).unwrap(), b"unresolved");
    assert_eq!(fs::read(&selected).unwrap(), fs::read(&manual).unwrap());
}
