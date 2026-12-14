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
