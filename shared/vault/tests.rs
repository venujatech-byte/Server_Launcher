use super::*;

#[test]
fn password_recovery_rewrap_and_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.slbackup");
    let data = br#"{"servers":[],"unknown":{"v":1}}"#;
    let mut v = Vault::create(&path, "sample phrase", data).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert!(Vault::open(&path).unwrap().unlock("incorrect").is_err());
    let recovery = v.issue_recovery_key().unwrap();
    let before = v.vault.body.clone();
    v.rewrap("next phrase").unwrap();
    assert_eq!(before, v.vault.body);
    assert!(Vault::open(&path).unwrap().unlock("sample phrase").is_err());
    let mut v = v.lock().unlock("next phrase").unwrap();
    let nonce = v.vault.header.body_nonce;
    v.save(data).unwrap();
    assert_ne!(nonce, v.vault.header.body_nonce);
    assert_ne!(before, v.vault.body);
    let recovered = Vault::open(&path).unwrap().recover(&recovery).unwrap();
    assert_eq!(&*recovered.read().unwrap(), data);
}

#[test]
fn local_key_mode_is_explicit_and_authenticated_without_os_access() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.slvault");
    let mut v = Vault::create(&path, "sample phrase", b"data").unwrap();
    assert!(Vault::open(&path).unwrap().unlock_os().is_err()); // no OS reference
    let recovery = v.issue_recovery_key().unwrap();
    let key = Zeroizing::new(random().unwrap());
    let mut header = v.vault.header.clone();
    header.primary = wrap(&v.key, &key, PRIMARY).unwrap();
    header.key_mode = Mode::Os { reference: "synthetic".into() };
    v.commit(header, v.vault.body.clone(), None).unwrap();
    assert!(Vault::open(&path).unwrap().unlock("sample phrase").is_err());
    assert!(Vault::open(&path).unwrap().open_slot(&key, false).is_ok());
    let mut tampered = Vault::open(&path).unwrap();
    tampered.header.key_mode = Mode::Os { reference: "wrong".into() };
    assert!(tampered.recover(&recovery).is_err());
    let mut recovered = Vault::open(&path).unwrap().recover(&recovery).unwrap();
    recovered.rewrap("next phrase").unwrap();
    assert_eq!(&*recovered.lock().unlock("next phrase").unwrap().read().unwrap(), b"data");
}

#[test]
fn replacing_snapshots_only_a_verified_current_generation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.slvault");
    let mut v = Vault::create(&path, "fixture", b"old").unwrap();
    let stale = Vault::open(&path).unwrap();
    let before = fs::read(&path).unwrap();
    let folder = dir.path().join("backups");
    fs::write(&folder, b"occupied").unwrap();
    assert!(v.replace_with_rollback(b"new").is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::rename(&folder, dir.path().join("other")).unwrap();
    let copy = v.replace_with_rollback(b"new").unwrap();
    assert_eq!(copy.parent(), Some(folder.as_path()));
    assert_eq!(&*Vault::open(&copy).unwrap().unlock("fixture").unwrap().read().unwrap(), b"old");
    assert!(stale.unlock("fixture").unwrap().replace_with_rollback(b"stale").is_err());
    assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
    assert_eq!(&*Vault::open(&path).unwrap().unlock("fixture").unwrap().read().unwrap(), b"new");
}

#[test]
fn corruption_limits_and_failed_updates_preserve_source() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.slbackup");
    let mut v = Vault::create(&path, "sample phrase", b"[]").unwrap();
    let key = v.issue_recovery_key().unwrap();
    let bytes = fs::read(&path).unwrap();
    assert!(Vault::create(&path, "another", b"changed").is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let mut bad = Vault::open(&path).unwrap();
    bad.header.primary.wrapped[0] ^= 1;
    assert!(bad.recover(&key).is_err()); // recovery must also authenticate the primary slot
    let mut bad = Vault::open(&path).unwrap();
    let Mode::Password { argon2id, .. } = &mut bad.header.key_mode else { panic!() };
    argon2id[0] = u32::MAX;
    assert!(bad.unlock("sample phrase").is_err());
    for i in [0, 7, 8, bytes.len() - 1] {
        fs::write(&path, &bytes[..i]).unwrap();
        assert!(Vault::open(&path).and_then(|v| v.recover(&key)).is_err());
    }
    assert!(v.save(b"changed").is_err());
    assert_eq!(fs::read(&path).unwrap(), &bytes[..bytes.len() - 1]);
}

#[test]
fn restore_validates_before_mutating_and_only_replaces_the_encrypted_destination() {
    let dir = tempfile::tempdir().unwrap();
    let target_path = dir.path().join("settings.slvault");
    let source_path = dir.path().join("fixture.slbackup");
    let mut target = Vault::create(&target_path, "active phrase", b"old").unwrap();
    let source = Vault::create(&source_path, "backup phrase", b"restored payload").unwrap();
    let before = fs::read(&target_path).unwrap();
    let source_bytes = fs::read(&source_path).unwrap();
    assert!(target.restore_with_rollback(&source, |_| Err("unrecognized schema".into())).is_err());
    assert_eq!(fs::read(&target_path).unwrap(), before);
    assert!(!dir.path().join("backups").exists());
    target.last_snapshot = Some(std::time::Instant::now());
    let outcome = target.restore_with_rollback(&source, |data| {
        assert_eq!(data, b"restored payload");
        Ok(())
    }).unwrap();
    let rollback = outcome.snapshot.unwrap();
    assert!(!outcome.cleanup_incomplete);
    assert!(Vault::open(&rollback).unwrap().header.managed_v1.is_none());
    assert_eq!(fs::read(&source_path).unwrap(), source_bytes);
    assert_eq!(&*Vault::open(&rollback).unwrap().unlock("active phrase").unwrap().read().unwrap(), b"old");
    assert_eq!(&*Vault::open(&target_path).unwrap().unlock("active phrase").unwrap().read().unwrap(), b"restored payload");
}

#[test]
fn a_rewrapped_destination_rejects_a_stale_restore_without_a_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("fixture.slvault");
    let backup = dir.path().join("source.slbackup");
    let mut stale = Vault::create(&target, "old phrase", b"original document").unwrap();
    let mut current = Vault::open(&target).unwrap().unlock("old phrase").unwrap();
    let source = Vault::create(&backup, "fixture backup", b"restored document").unwrap();
    let original_source = fs::read(&backup).unwrap();

    current.rewrap("next phrase").unwrap();
    assert_eq!(current.vault.body, stale.vault.body);
    let rewrapped_target = fs::read(&target).unwrap();
    let error = stale.restore_with_rollback(&source, |data| {
        assert_eq!(data, b"restored document");
        Ok(())
    }).err().expect("stale restore must not commit");
    assert_eq!(error, "Vault changed. Reopen before saving.");
    assert_eq!(fs::read(&target).unwrap(), rewrapped_target);
    assert_eq!(fs::read(&backup).unwrap(), original_source);
    assert!(!dir.path().join("backups").exists());
    assert_eq!(&*current.read().unwrap(), b"original document");
}

#[test]
fn managed_snapshots_are_throttled_and_do_not_remove_unmanaged_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.slvault");
    let mut target = Vault::create(&path, "sample", b"start").unwrap();
    let manual = target.replace_with_rollback(b"manual").unwrap();
    let first = target.save_with_snapshots(b"first").unwrap().snapshot.unwrap();
    assert!(target.save_with_snapshots(b"next").unwrap().snapshot.is_none());
    let backup_dir = first.parent().unwrap();
    let unrelated = backup_dir.join("do-not-touch.slbackup");
    fs::write(&unrelated, b"fixture").unwrap();
    for i in 0..11 {
        target.last_snapshot = None; // Advance the synthetic interval without sleeping.
        let outcome = target.save_with_snapshots(&[i]).unwrap();
        assert!(!outcome.cleanup_incomplete);
        assert!(outcome.snapshot.unwrap().exists());
    }
    assert!(manual.exists());
    assert_eq!(fs::read(&unrelated).unwrap(), b"fixture");
    assert_eq!(fs::read_dir(backup_dir).unwrap().count(), 12); // ten managed + two unrelated
    assert_eq!(&*target.read().unwrap(), &[10]);
}

#[test]
fn legacy_archival_preserves_exact_bytes_and_refuses_invalid_or_occupied_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("servers.json");
    let archive = source.with_extension("slarchive");
    let original = br#"{ "servers": [], "unknown": {"nested":true} }"#;
    fs::write(&source, original).unwrap();
    assert!(Vault::archive_legacy(&source, &archive, "archive phrase", |_| Err("invalid fixture".into())).is_err());
    assert!(!archive.exists());
    Vault::archive_legacy(&source, &archive, "archive phrase", |bytes| {
        serde_json::from_slice::<serde_json::Value>(bytes).map(|_| ()).map_err(|_| "invalid JSON".into())
    }).unwrap();
    assert_eq!(&*Vault::open(&archive).unwrap().unlock("archive phrase").unwrap().read().unwrap(), original);
    let stored = fs::read(&archive).unwrap();
    assert!(Vault::archive_legacy(&source, &archive, "new phrase", |_| Ok(())).is_err());
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(fs::read(&archive).unwrap(), stored);
}

#[test]
fn managed_and_manual_history_have_distinct_authenticated_provenance() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.slvault");
    let mut vault = Vault::create(&path, "first synthetic password", b"fixture").unwrap();
    let manual = vault.replace_with_rollback(b"fixture").unwrap();
    let managed = vault
        .save_with_snapshots(b"next fixture")
        .unwrap()
        .snapshot
        .unwrap();
    let manual_bytes = fs::read(&manual).unwrap();
    let mut old = Vault::open(&path)
        .unwrap()
        .unlock("first synthetic password")
        .unwrap();
    vault.rewrap("next synthetic password").unwrap();

    let manual_envelope = Vault::open(&manual).unwrap();
    let managed_envelope = Vault::open(&managed).unwrap();
    let mut wrong_key = Zeroizing::new([0; 32]);
    wrong_key[0] = vault.key[0] ^ 1;
    // The current data key authenticates both old envelopes, even after rewrap.
    for archive in [&manual_envelope, &managed_envelope] {
        assert_eq!(&*archive.verify(&vault.key).unwrap(), b"fixture");
        assert!(archive.verify(&wrong_key).is_err());
    }
    assert!(manual_envelope.header.managed_v1.is_none());
    let role = managed_envelope.header.managed_v1.unwrap();
    assert!(managed.file_name().unwrap().to_str().unwrap().starts_with("auto-v1-"));
    let mut relabeled = managed_envelope;
    relabeled.header.managed_v1 = None;
    assert!(relabeled.verify(&vault.key).is_err());
    relabeled.header.managed_v1 = Some(ManagedSnapshot { id: [0; 16], ..role });
    assert!(relabeled.verify(&vault.key).is_err());
    assert!(old.save(b"stale write").is_err());
    assert_eq!(fs::read(&manual).unwrap(), manual_bytes);
    assert!(Vault::open(&manual)
        .unwrap()
        .unlock("next synthetic password")
        .is_err());
    assert_eq!(
        &*manual_envelope
            .unlock("first synthetic password")
            .unwrap()
            .read()
            .unwrap(),
        b"fixture"
    );
    assert_eq!(&*vault.read().unwrap(), b"next fixture");
}
