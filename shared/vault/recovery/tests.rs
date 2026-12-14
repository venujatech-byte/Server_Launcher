use super::*;
use KeyChangeError::{Rejected, ReopenRequired};

const OLD: &str = "fixture first password";
const NEW: &str = "second fixture password";
const DATA: &[u8] = br#"{"servers":[],"unknown":true}"#;

#[test]
fn reset_authenticates_and_validates_without_reencrypting_or_touching_archives() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.slvault");
    let mut vault = Vault::create(&path, OLD, b"archive").unwrap();
    let key = vault.issue_recovery_key().unwrap();
    let prior = vault.replace_with_rollback(DATA).unwrap();
    let prior_bytes = fs::read(&prior).unwrap();
    let before = fs::read(&path).unwrap();
    let open = || Vault::open(&path).unwrap();
    for bad in ["short", "            ", "first\nsecond phrase", &key] {
        assert_eq!(
            open().reset_password_with_recovery(&key, bad, |_| unreachable!()),
            Err(Rejected)
        );
    }
    let bad_key = URL_SAFE_NO_PAD.encode([0u8; 32]);
    assert_eq!(
        open().reset_password_with_recovery(&bad_key, NEW, |_| unreachable!()),
        Err(Rejected)
    );
    assert_eq!(
        open().reset_password_with_recovery(&key, NEW, |_| Err("invalid schema".into())),
        Err(Rejected)
    );
    assert_eq!(fs::read(&path).unwrap(), before);

    open()
        .reset_password_with_recovery(&key, NEW, |data| {
            assert_eq!(data, DATA);
            Ok(())
        })
        .unwrap();
    assert!(open().unlock(OLD).is_err());
    let new = open().unlock(NEW).unwrap();
    assert_eq!(&*new.read().unwrap(), DATA);
    assert_eq!(new.vault.body, vault.vault.body);
    assert_ne!(new.vault.tag, vault.vault.tag);
    assert_eq!(
        serde_json::to_vec(&new.vault.header.recovery).unwrap(),
        serde_json::to_vec(&vault.vault.header.recovery).unwrap()
    );
    assert!(open().recover(&key).is_ok());
    assert_eq!(fs::read(&prior).unwrap(), prior_bytes);
    assert_eq!(
        &*Vault::open(&prior)
            .unwrap()
            .recover(&key)
            .unwrap()
            .read()
            .unwrap(),
        b"archive"
    );
}

#[test]
fn reset_fails_closed_on_unsupported_mode_or_an_intervening_header_change() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.slvault");
    let mut current = Vault::create(&path, OLD, DATA).unwrap();
    let key = current.issue_recovery_key().unwrap();
    let stale = Vault::open(&path).unwrap();
    current.rewrap(NEW).unwrap();
    let before = fs::read(&path).unwrap();
    assert_eq!(
        stale.reset_password_with_recovery(&key, OLD, |_| Ok(())),
        Err(ReopenRequired)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let mut header = current.vault.header.clone();
    header.key_mode = Mode::Os {
        reference: "synthetic".into(),
    };
    current
        .commit(header, current.vault.body.clone(), None)
        .unwrap();
    let os = fs::read(&path).unwrap();
    assert_eq!(
        current
            .lock()
            .reset_password_with_recovery(&key, OLD, |_| unreachable!()),
        Err(Rejected)
    );
    assert_eq!(fs::read(&path).unwrap(), os);
}

fn stage(vault: &UnlockedVault) -> (RecoveryConfirmation, Zeroizing<String>) {
    let proposal = vault.propose_recovery_key().unwrap();
    let saved = Zeroizing::new(proposal.visible_key().unwrap().to_owned());
    (proposal.hide(), saved)
}

#[test]
fn rotation_requires_the_exact_hidden_key_current_password_and_generation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.slvault");
    let mut vault = Vault::create(&path, OLD, DATA).unwrap();
    let original = vault.issue_recovery_key().unwrap();
    let before = fs::read(&path).unwrap();
    drop(vault.propose_recovery_key().unwrap());
    drop(stage(&vault));
    let mut expired = vault.propose_recovery_key().unwrap();
    let recorded = Zeroizing::new(expired.visible_key().unwrap().to_owned());
    expired.pending.created -= LIFETIME;
    assert!(expired.visible_key().is_none());
    assert_eq!(
        vault.confirm_recovery_key(expired.hide(), &recorded, OLD),
        Err(Rejected)
    );
    for invalid in [&original[..], &original[..42], ""] {
        let pending = stage(&vault).0;
        assert_eq!(
            vault.confirm_recovery_key(pending, invalid, OLD),
            Err(Rejected)
        );
    }
    let (pending, key) = stage(&vault);
    assert_eq!(
        vault.confirm_recovery_key(pending, &key, NEW),
        Err(Rejected)
    );
    let other = dir.path().join("archive.slbackup");
    fs::copy(&path, &other).unwrap();
    let mut copy = Vault::open(&other).unwrap().recover(&original).unwrap();
    let (pending, key) = stage(&vault);
    assert_eq!(copy.confirm_recovery_key(pending, &key, OLD), Err(Rejected));
    assert_eq!(fs::read(&other).unwrap(), before);
    assert_eq!(fs::read(&path).unwrap(), before);

    let mut stale = Vault::open(&path).unwrap().recover(&original).unwrap();
    let (pending, key) = stage(&vault);
    let (other_pending, other_key) = stage(&stale);
    vault.rewrap(NEW).unwrap();
    let rewrapped = fs::read(&path).unwrap();
    assert_eq!(
        vault.confirm_recovery_key(pending, &key, NEW),
        Err(Rejected)
    );
    assert_eq!(
        stale.confirm_recovery_key(other_pending, &other_key, OLD),
        Err(ReopenRequired)
    );
    assert_eq!(fs::read(&path).unwrap(), rewrapped);
    assert!(Vault::open(&path).unwrap().recover(&original).is_ok());
}

#[test]
fn staged_issuance_and_rotation_preserve_password_ciphertext_and_old_recovery_archives() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.slvault");
    let mut vault = Vault::create(&path, OLD, DATA).unwrap();
    let open = || Vault::open(&path).unwrap();
    let (pending, first) = stage(&vault);
    assert!(open().recover(&first).is_err());
    vault.confirm_recovery_key(pending, &first, OLD).unwrap();
    let prior = vault.replace_with_rollback(DATA).unwrap();
    let bytes = fs::read(&prior).unwrap();
    let before = open();
    let (pending, second) = stage(&vault);
    assert!(open().recover(&first).is_ok());
    vault.confirm_recovery_key(pending, &second, OLD).unwrap();
    assert_eq!(open().body, before.body);
    assert_eq!(open().header.primary.wrapped, before.header.primary.wrapped);
    assert!(open().unlock(OLD).is_ok());
    assert!(open().recover(&first).is_err());
    open()
        .reset_password_with_recovery(&second, NEW, |_| Ok(()))
        .unwrap();
    assert_eq!(&*open().unlock(NEW).unwrap().read().unwrap(), DATA);
    assert!(Vault::open(&prior).unwrap().recover(&first).is_ok());
    assert!(Vault::open(&prior).unwrap().recover(&second).is_err());
    assert_eq!(fs::read(&prior).unwrap(), bytes);
}

#[test]
fn password_change_reauthenticates_and_preserves_the_other_slot_and_ciphertext() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.slvault");
    let mut live = Vault::create(&path, OLD, DATA).unwrap();
    let recovery = live.issue_recovery_key().unwrap();
    let open = || Vault::open(&path).unwrap();
    let mut stale = open().recover(&recovery).unwrap();
    let old = fs::read(&path).unwrap();
    for (current, next) in [
        ("wrong", NEW),
        (OLD, OLD),
        (OLD, &recovery[..]),
        (OLD, "short"),
    ] {
        assert_eq!(live.change_password(current, next), Err(Rejected));
        assert_eq!(fs::read(&path).unwrap(), old);
    }

    live.change_password(OLD, NEW).unwrap();
    let fresh = fs::read(&path).unwrap();
    assert_eq!(stale.vault.body, live.vault.body);
    assert_eq!(stale.vault.header.body_nonce, live.vault.header.body_nonce);
    assert_ne!(
        stale.vault.header.primary.wrapped,
        live.vault.header.primary.wrapped
    );
    assert_eq!(stale.change_password(OLD, NEW), Err(ReopenRequired));
    assert_eq!(fs::read(&path).unwrap(), fresh);
    assert!(!dir.path().join("backups").exists());
    assert!(open().unlock(OLD).is_err());
    assert_eq!(&*open().unlock(NEW).unwrap().read().unwrap(), DATA);
    assert_eq!(&*open().recover(&recovery).unwrap().read().unwrap(), DATA);
}

#[test]
fn commit_rejects_an_authenticated_but_different_reopen_while_holding_the_writer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.slvault");
    let mut vault = Vault::create(&path, OLD, DATA).unwrap();
    let key = vault.issue_recovery_key().unwrap();
    let stale = Vault::open(&path).unwrap().recover(&key).unwrap();
    let outcome = vault.commit_slot(vault.vault.header.clone(), |disk| {
        assert!(file::writer_guard(&path).is_err());
        assert_eq!(disk.body, stale.vault.body);
        assert_ne!(disk.tag, stale.vault.tag);
        Ok(stale)
    });
    assert_eq!(outcome, Err(ReopenRequired));
    assert!(file::writer_guard(&path).is_ok());
    assert_eq!(
        &*Vault::open(&path)
            .unwrap()
            .recover(&key)
            .unwrap()
            .read()
            .unwrap(),
        DATA
    );
}
