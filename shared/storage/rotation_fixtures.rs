//! Synthetic app boundary for ordinary settings autosaves. The active backend
//! is not wired. Restore is intentionally not an autosave: it must go through
//! reviewed rollback-first publication even while the periodic timer is armed.

use super::prepare_credential_free_settings as validated_payload;
use launcher_core::vault::{SnapshotSave, UnlockedVault, Vault};
use std::{
    fs::{self, File, FileTimes},
    time::{Duration, UNIX_EPOCH},
};

const PASS: &str = "disposable rotation fixture";
const ORIGINAL: &[u8] = br#"{"servers":[],"ssh_hosts":[],"theme":"dark","future":{"keep":1}}"#;
const PREVIOUS: &[u8] = br#"{"servers":[],"ssh_hosts":[],"theme":"dark","future":{"keep":2}}"#;
const CURRENT: &[u8] = br#"{"servers":[],"ssh_hosts":[],"theme":"dark","future":{"keep":3}}"#;

fn request_periodic_save(vault: &mut UnlockedVault, bytes: &[u8]) -> Result<SnapshotSave, String> {
    let candidate = validated_payload(bytes)?;
    vault.save_with_snapshots(&candidate)
}

#[test]
fn admitted_settings_rotate_only_authentic_generations_for_the_held_vault() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings-fixture.slvault");
    let mut current = Vault::create(&path, PASS, &validated_payload(ORIGINAL).unwrap()).unwrap();
    let first = request_periodic_save(&mut current, PREVIOUS).unwrap();
    assert!(!first.cleanup_incomplete);
    let oldest = first.snapshot.unwrap();
    let retained_before = fs::read(&oldest).unwrap();

    let ciphertext_before = fs::read(&path).unwrap();
    let invalid = br#"{"servers":[],"ssh_hosts":[],"ssh_idle":{"unrecognized":true}}"#;
    assert!(request_periodic_save(&mut current, invalid).is_err());
    assert_eq!(fs::read(&path).unwrap(), ciphertext_before);
    let backups = oldest.parent().unwrap();
    assert_eq!(fs::read_dir(backups).unwrap().count(), 1);
    assert_eq!(fs::read(&oldest).unwrap(), retained_before);

    // Publish genuine managed snapshots to cross the retention limit. Renaming
    // a copied envelope would not authenticate the new ID. Pin times instead of
    // sleeping or relying on filesystem timestamp resolution.
    let file = oldest.file_stem().unwrap().to_str().unwrap();
    let (prefix, _) = file.split_at(file.len() - 22);
    let managed_name =
        |first: char| backups.join(format!("{prefix}{first}{}.slvault", "A".repeat(21)));
    let year_2000 = UNIX_EPOCH + Duration::from_secs(946_684_800);
    let mark_time = |path: &std::path::Path, offset| {
        File::options()
            .read(true)
            .write(true)
            .open(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(year_2000 + Duration::from_secs(offset)))
            .unwrap();
    };
    mark_time(&oldest, 1);
    let peers = (0..9)
        .map(|index| {
            let mut reopened = Vault::open(&path).unwrap().unlock(PASS).unwrap();
            let save = request_periodic_save(&mut reopened, PREVIOUS).unwrap();
            assert!(!save.cleanup_incomplete);
            let peer = save.snapshot.unwrap();
            mark_time(&peer, 10 + index as u64);
            peer
        })
        .collect::<Vec<_>>();

    // Both names have the right prefix and canonical ID shape. The first is
    // an untagged vault; the damaged copy advertises a different ID. Neither
    // is a managed candidate. A damaged matching ID must stop all pruning.
    let foreign = managed_name('K');
    Vault::create(&foreign, PASS, &validated_payload(CURRENT).unwrap()).unwrap();
    let foreign_bytes = fs::read(&foreign).unwrap();
    mark_time(&foreign, 0);
    let corrupt = managed_name('L');
    let mut corrupt_bytes = retained_before.clone();
    *corrupt_bytes.last_mut().unwrap() ^= 1;
    fs::copy(&oldest, &corrupt).unwrap();
    fs::write(&corrupt, &corrupt_bytes).unwrap();
    mark_time(&corrupt, 0);
    let unmanaged = backups.join("manually-retained.slvault");
    fs::copy(&oldest, &unmanaged).unwrap();
    assert_eq!(fs::read_dir(backups).unwrap().count(), 13);

    // Reopen the fixture (no wall-clock delay) to start a new ordinary save
    // interval. The previous validated generation should be snapshotted first.
    let mut reopened = Vault::open(&path).unwrap().unlock(PASS).unwrap();
    let save = request_periodic_save(&mut reopened, CURRENT).unwrap();
    assert!(!save.cleanup_incomplete);
    let newest = save.snapshot.unwrap();
    assert!(!oldest.exists());
    assert!(peers.iter().all(|peer| peer.is_file()));
    assert_eq!(fs::read_dir(backups).unwrap().count(), 13); // ten authentic managed, three ignored.
    assert_eq!(fs::read(&foreign).unwrap(), foreign_bytes);
    assert_eq!(fs::read(&corrupt).unwrap(), corrupt_bytes);
    assert_eq!(fs::read(&unmanaged).unwrap(), retained_before);
    assert_eq!(
        Vault::open(&newest)
            .unwrap()
            .unlock(PASS)
            .unwrap()
            .read()
            .unwrap(),
        validated_payload(PREVIOUS).unwrap(),
    );
    assert_eq!(
        reopened.read().unwrap(),
        validated_payload(CURRENT).unwrap()
    );
    assert!(!dir.path().join(".launcher-vault").exists());
}
