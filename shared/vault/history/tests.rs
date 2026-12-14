use super::*;
use std::time::SystemTime;

const PASSWORD: &str = "synthetic history password";

fn fixture() -> (tempfile::TempDir, UnlockedVault) {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::create(&dir.path().join("settings.slvault"), PASSWORD, b"initial").unwrap();
    (dir, vault)
}

fn id(n: u8) -> [u8; 16] {
    [n; 16]
}

fn save(vault: &mut UnlockedVault, n: u8) -> SnapshotSave {
    vault.save_snapshotted(&[n], id(n)).unwrap()
}

fn tagged_path(vault: &UnlockedVault, n: u8) -> PathBuf {
    let role = ManagedSnapshot {
        owner: vault.snapshot_owner().unwrap(),
        id: id(n),
    };
    vault.backup_dir().join(role.filename())
}

fn stamp_age(path: &Path, seconds: u64) {
    // Change only fixture mtimes after a real snapshot has been created.
    let future = SystemTime::now() + Duration::from_secs(24 * 60 * 60 + seconds * 60);
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(future))
        .unwrap();
}

fn seed_ten(vault: &mut UnlockedVault) -> Vec<PathBuf> {
    (1..=10)
        .map(|n| {
            let outcome = save(vault, n);
            assert!(!outcome.cleanup_incomplete);
            let path = outcome.snapshot.unwrap();
            stamp_age(&path, n.into());
            path
        })
        .collect()
}

fn full_history_with_blocked_cleanup(vault: &mut UnlockedVault) -> (Vec<PathBuf>, PathBuf) {
    let retained = seed_ten(vault);
    let then_remove = tagged_path(vault, 200);
    let bad = tempfile::NamedTempFile::new_in(vault.backup_dir()).unwrap();
    bad.persist_noclobber(&then_remove).unwrap();
    let outcome = save(vault, 11);
    assert!(outcome.cleanup_incomplete);
    let latest = outcome.snapshot.unwrap();
    assert!(latest.exists() && retained.iter().all(|path| path.exists()));
    fs::remove_file(then_remove).unwrap();
    (retained, latest)
}

#[test]
fn real_snapshots_prune_by_age_and_always_keep_the_just_published_generation() {
    let (_temp, mut vault) = fixture();
    let previous = seed_ten(&mut vault);
    let latest = save(&mut vault, 11);
    assert!(!latest.cleanup_incomplete);
    let current = latest.snapshot.unwrap();
    // The fixture's previous snapshots have future mtimes; the real freshly
    // published one is still retained even though it sorts earliest.
    assert!(current.exists());
    assert!(!previous[0].exists());
    assert!(previous[1..].iter().all(|path| path.exists()));
    assert_eq!(fs::read_dir(vault.backup_dir()).unwrap().count(), 10);
    assert_eq!(
        &**Vault::open(&current).unwrap().verify(&vault.key).unwrap(),
        &[10]
    );
    assert_eq!(&**vault.read().unwrap(), &[11]);
}

#[test]
fn renamed_manual_legacy_and_wrong_owner_files_are_preserved() {
    let (_temp, mut vault) = fixture();
    let manual = vault.replace_with_rollback(b"manual update").unwrap();
    let previous = seed_ten(&mut vault);
    let renamed_manual = tagged_path(&vault, 17);
    fs::copy(&manual, &renamed_manual).unwrap();
    let wrong_id = tagged_path(&vault, 18);
    fs::copy(&previous[2], &wrong_id).unwrap();

    let other_source = vault.vault.path.with_file_name("other-vault.slvault");
    fs::copy(&vault.vault.path, &other_source).unwrap();
    let mut other = Vault::open(&other_source)
        .unwrap()
        .unlock(PASSWORD)
        .unwrap();
    let foreign = save(&mut other, 19).snapshot.unwrap();
    assert!(Vault::open(&foreign).unwrap().verify(&vault.key).is_ok());
    let wrong_owner = tagged_path(&vault, 19);
    fs::copy(&foreign, &wrong_owner).unwrap();

    let legacy = vault
        .backup_dir()
        .join("auto-previous-format-untagged.slvault");
    fs::copy(&manual, &legacy).unwrap();
    fs::remove_file(&manual).unwrap();
    let copies = [&renamed_manual, &wrong_id, &foreign, &wrong_owner, &legacy];
    let preserved: Vec<_> = copies.iter().map(|path| fs::read(path).unwrap()).collect();
    let newer = save(&mut vault, 11);
    assert!(!newer.cleanup_incomplete);
    assert!(!previous[0].exists());
    for (path, content) in copies.into_iter().zip(preserved) {
        assert_eq!(fs::read(path).unwrap(), content);
    }
}

#[test]
fn occupied_auto_identity_does_not_clobber_or_advance_the_live_vault() {
    let (_temp, mut vault) = fixture();
    let first = save(&mut vault, 22).snapshot.unwrap();
    let original_history = fs::read(&first).unwrap();
    let original_active = fs::read(&vault.vault.path).unwrap();
    let last_snapshot = vault.last_snapshot;
    assert!(vault.save_snapshotted(b"must not publish", id(22)).is_err());
    assert_eq!(fs::read(&first).unwrap(), original_history);
    assert_eq!(fs::read(&vault.vault.path).unwrap(), original_active);
    assert_eq!(vault.last_snapshot, last_snapshot);
}

#[test]
fn damaged_matching_role_blocks_all_deletions_but_reports_a_saved_live_generation() {
    let (_temp, mut vault) = fixture();
    let retained = seed_ten(&mut vault);
    let damaged = &retained[6];
    let mut bytes = fs::read(damaged).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(damaged, &bytes).unwrap();

    let outcome = save(&mut vault, 11);
    assert!(outcome.cleanup_incomplete);
    assert!(outcome.snapshot.unwrap().exists());
    assert!(retained.iter().all(|path| path.exists()));
    assert_eq!(fs::read(damaged).unwrap(), bytes);
    assert_eq!(&**vault.read().unwrap(), &[11]);
}

#[test]
fn new_data_key_in_the_same_path_preserves_all_prior_history() {
    let (_temp, mut vault) = fixture();
    let retained = seed_ten(&mut vault);
    let original_namespace = vault.snapshot_owner().unwrap();
    let active = vault.vault.path.clone();
    drop(vault);
    fs::rename(&active, active.with_extension("old-active")).unwrap();
    let mut replacement = Vault::create(&active, PASSWORD, b"new data key").unwrap();
    assert_eq!(replacement.snapshot_owner().unwrap(), original_namespace);
    assert!(save(&mut replacement, 11).cleanup_incomplete);
    assert!(retained.iter().all(|path| path.exists()));
    assert!(tagged_path(&replacement, 11).exists());
}

#[test]
fn bounded_scan_cannot_remove_a_partial_result_or_follow_oversized_candidates() {
    let (_temp, mut vault) = fixture();
    let (retained, current) = full_history_with_blocked_cleanup(&mut vault);
    let role = Vault::open(&current).unwrap().header.managed_v1.unwrap();
    let single_len = fs::metadata(&current).unwrap().len();

    let guard = file::writer_guard(&vault.vault.path).unwrap();
    for limits in [
        scan::Limits {
            entries: 10,
            ..scan::Limits::DEFAULT
        },
        scan::Limits {
            bytes: single_len,
            ..scan::Limits::DEFAULT
        },
    ] {
        assert!(vault.trim_snapshots(role, &current, limits).is_err());
        assert!(current.exists() && retained.iter().all(|path| path.exists()));
    }
    let huge = tagged_path(&vault, 202);
    let file = tempfile::NamedTempFile::new_in(vault.backup_dir()).unwrap();
    file.as_file().set_len(file::MAX_ENVELOPE_LEN + 1).unwrap();
    file.persist_noclobber(&huge).unwrap();
    assert!(vault
        .trim_snapshots(role, &current, scan::Limits::DEFAULT)
        .is_err());
    assert!(huge.exists() && retained.iter().all(|path| path.exists()));

    fs::remove_file(huge).unwrap();
    vault
        .trim_snapshots(role, &current, scan::Limits::DEFAULT)
        .unwrap();
    assert!(!retained[0].exists());
    assert!(current.exists() && retained[1..].iter().all(|path| path.exists()));
    drop(guard);
}

#[test]
fn stale_active_generation_cannot_delete_even_a_complete_preflight_set() {
    let (_temp, mut vault) = fixture();
    let (retained, current) = full_history_with_blocked_cleanup(&mut vault);
    let role = Vault::open(&current).unwrap().header.managed_v1.unwrap();
    let stale = Vault::open(&vault.vault.path)
        .unwrap()
        .unlock(PASSWORD)
        .unwrap();
    vault.save(b"new active generation").unwrap();

    let _guard = file::writer_guard(&vault.vault.path).unwrap();
    assert!(stale
        .trim_snapshots(role, &current, scan::Limits::DEFAULT)
        .is_err());
    assert!(current.exists() && retained.iter().all(|path| path.exists()));
    assert_eq!(&**vault.read().unwrap(), b"new active generation");
}

#[test]
fn managed_copy_survives_rewrap_and_its_old_factors_remain_usable() {
    let (_temp, mut vault) = fixture();
    let old_recovery = vault.issue_recovery_key().unwrap();
    let before_rewrap = save(&mut vault, 1).snapshot.unwrap();
    let bytes = fs::read(&before_rewrap).unwrap();
    vault.rewrap("next synthetic password").unwrap();
    let new_recovery = vault.issue_recovery_key().unwrap();
    assert!(!save(&mut vault, 2).cleanup_incomplete);

    assert_eq!(fs::read(&before_rewrap).unwrap(), bytes);
    let old = || Vault::open(&before_rewrap).unwrap();
    assert_eq!(
        &**old().unlock(PASSWORD).unwrap().read().unwrap(),
        b"initial"
    );
    assert_eq!(
        &**old().recover(&old_recovery).unwrap().read().unwrap(),
        b"initial"
    );
    assert!(old().unlock("next synthetic password").is_err());
    assert!(old().recover(&new_recovery).is_err());
}

#[test]
fn untagged_slv1_header_has_original_canonical_bytes() {
    #[derive(Serialize)]
    struct OriginalHeader<'a> {
        key_mode: &'a Mode,
        primary: &'a Slot,
        recovery: &'a Option<Slot>,
        body_nonce: Nonce,
        header_nonce: Nonce,
    }

    let (_temp, mut vault) = fixture();
    let header = &vault.vault.header;
    let expected = serde_json::to_vec(&OriginalHeader {
        key_mode: &header.key_mode,
        primary: &header.primary,
        recovery: &header.recovery,
        body_nonce: header.body_nonce,
        header_nonce: header.header_nonce,
    })
    .unwrap();
    let encoded = fs::read(&vault.vault.path).unwrap();
    let len = u32::from_be_bytes(encoded[4..8].try_into().unwrap()) as usize;
    assert_eq!(&encoded[8..8 + len], expected);
    let manual = vault.replace_with_rollback(b"updated").unwrap();
    assert!(Vault::open(&manual).unwrap().header.managed_v1.is_none());
    assert!(Vault::open(&vault.vault.path)
        .unwrap()
        .header
        .managed_v1
        .is_none());
}

#[test]
fn an_explicit_key_slot_edit_disarms_management_of_that_copy() {
    let (_temp, mut vault) = fixture();
    let managed = save(&mut vault, 24).snapshot.unwrap();
    let mut edited = Vault::open(&managed).unwrap().unlock(PASSWORD).unwrap();
    edited
        .rewrap("explicitly selected backup password")
        .unwrap();
    assert!(Vault::open(&managed).unwrap().header.managed_v1.is_none());

    let before = fs::read(&managed).unwrap();
    for n in 1..=11 {
        assert!(!save(&mut vault, n).cleanup_incomplete);
    }
    assert_eq!(fs::read(&managed).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn automatic_snapshot_refuses_existing_non_private_backup_directory_before_save() {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let (_temp, mut vault) = fixture();
    let path = vault.backup_dir();
    fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    let before = fs::read(&vault.vault.path).unwrap();
    assert!(vault.save_snapshotted(b"no publication", id(25)).is_err());
    assert_eq!(fs::read(&vault.vault.path).unwrap(), before);
    assert_eq!(fs::read_dir(path).unwrap().count(), 0);
}
