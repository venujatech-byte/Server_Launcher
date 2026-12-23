use super::*;
use crate::vault::{
    profile::ProtectedProfileSession,
    KeyChangeError,
    KeyChangeOutcome::{Changed, Rejected, ReopenRequired},
};

const NEW: &str = "synthetic replacement passphrase";

fn opened(f: &Fixture, password: &str) -> ProtectedProfileSession {
    let ColdProfile::Protected(lease) = f.root().cold_profile().unwrap() else {
        panic!("fixture should require authentication")
    };
    let (session, payload) = lease.unlock(password).unwrap();
    assert_eq!(payload.as_slice(), PAYLOAD);
    session
}

#[test]
fn descriptor_factors_keep_ciphertext_validate_recovery_and_require_fresh_sign_in() {
    let f = Fixture::new();
    f.prepare().unwrap().confirm(PASSWORD).unwrap();
    let home = f.0.path();
    let path = f.path(".launcher-vault/settings.slvault");
    let archive = f.path(".launcher-vault/before-protection.slarchive");
    let exact_archive = fs::read(&archive).unwrap();
    let original = Vault::open(&path).unwrap();
    let session = opened(&f, PASSWORD);
    let Rejected(session) = session.disable_sign_in_with_pin(home, "0123") else {
        panic!("A profile without a PIN must still require its master password")
    };
    assert!(!session.has_recovery_key());
    let cancel = session.propose_recovery_key(home).unwrap();
    drop(cancel.hide());
    let invalid = session.propose_recovery_key(home).unwrap();
    let Rejected(session) = session.confirm_recovery_key(home, invalid.hide(), "wrong", PASSWORD)
    else {
        panic!("invalid confirmation must not authorise a write")
    };
    let offer = session.propose_recovery_key(home).unwrap();
    let recovery = Zeroizing::new(offer.visible_key().unwrap().to_owned());
    assert_eq!(Vault::open(&path).unwrap().tag, original.tag);
    let Changed(session) = session.confirm_recovery_key(home, offer.hide(), &recovery, PASSWORD)
    else {
        panic!("could not install verified recovery slot")
    };
    assert!(session.has_recovery_key());
    let after = Vault::open(&path).unwrap();
    assert_eq!(after.body, original.body);
    assert_eq!(
        after.header.primary.wrapped,
        original.header.primary.wrapped
    );
    assert_ne!(after.tag, original.tag);
    let stale = session.propose_recovery_key(home).unwrap();
    let stale_text = Zeroizing::new(stale.visible_key().unwrap().to_owned());
    let Rejected(session) = session.change_password(home, "wrong", NEW) else {
        panic!()
    };
    let Rejected(session) = session.change_password(home, PASSWORD, &recovery) else {
        panic!()
    };
    assert_eq!(Vault::open(&path).unwrap().tag, after.tag);
    let Changed(session) = session.change_password(home, PASSWORD, NEW) else {
        panic!()
    };
    let Rejected(session) = session.confirm_recovery_key(home, stale.hide(), &stale_text, NEW)
    else {
        panic!()
    };
    assert!(f.root().cold_profile().is_err());
    drop(session);
    assert!(Vault::open(&path).unwrap().unlock(PASSWORD).is_err());
    drop(opened(&f, NEW));
    let saved = fs::read(&path).unwrap();
    let reset = |code: &str, replacement: &str| {
        f.root()
            .reset_password_with_recovery(code, replacement, |bytes| {
                assert_eq!(bytes, PAYLOAD);
                Ok(())
            })
    };
    assert_eq!(reset(&stale_text, PASSWORD), Err(KeyChangeError::Rejected));
    assert_eq!(reset(&recovery, &recovery), Err(KeyChangeError::Rejected));
    assert_eq!(
        f.root()
            .reset_password_with_recovery(&recovery, PASSWORD, |_| Err("unsupported".into())),
        Err(KeyChangeError::Rejected)
    );
    assert_eq!(fs::read(&path).unwrap(), saved);
    reset(&recovery, PASSWORD).unwrap();
    assert!(Vault::open(&path).unwrap().unlock(NEW).is_err());
    drop(opened(&f, PASSWORD));
    let reset = Vault::open(&path).unwrap();
    assert_eq!(reset.body, original.body);
    assert_eq!(reset.header.body_nonce, original.header.body_nonce);
    assert_eq!(
        reset.header.recovery.unwrap().wrapped,
        after.header.recovery.unwrap().wrapped
    );
    assert_eq!(fs::read(archive).unwrap(), exact_archive);
    assert_eq!(fs::read(f.path("servers.json")).unwrap(), LEGACY);
}

#[test]
fn descriptor_factor_edits_refuse_another_home_pending_writes_and_substituted_files() {
    let f = Fixture::new();
    let other = Fixture::new();
    f.prepare().unwrap().confirm(PASSWORD).unwrap();
    let active = f.path(".launcher-vault/settings.slvault");
    let original = fs::read(&active).unwrap();
    let session = opened(&f, PASSWORD);
    assert!(session.propose_recovery_key(other.0.path()).is_err());
    assert!(matches!(
        session.change_password(other.0.path(), PASSWORD, NEW),
        ReopenRequired
    ));
    let session = opened(&f, PASSWORD);
    let previous = f.path(".launcher-vault/previous");
    fs::rename(&active, &previous).unwrap();
    fs::copy(&previous, &active).unwrap();
    assert!(matches!(
        session.change_password(f.0.path(), PASSWORD, NEW),
        ReopenRequired
    ));
    let session = opened(&f, PASSWORD);
    let evidence = f.path(".launcher-vault/.settings-save-pending");
    fs::write(&evidence, b"do not overwrite").unwrap();
    assert!(matches!(
        session.change_password(f.0.path(), PASSWORD, NEW),
        ReopenRequired
    ));
    assert_eq!(fs::read(evidence).unwrap(), b"do not overwrite");
    assert_eq!(fs::read(active).unwrap(), original);
}
