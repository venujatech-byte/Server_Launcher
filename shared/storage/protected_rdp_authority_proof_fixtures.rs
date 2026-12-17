use super::super::{
    active_payload,
    cold_startup::protected_rdp_authority_proof::{endpoint, Route, TrustReview, CONFLICT},
};
use super::{active_for_save, Fixture, ProtectedStartup, PHRASE};
use crate::config::SshRemoteHost;
use launcher_core::vault::Vault;
use std::fs;

const RDP: &[u8] = br#"{"servers":[],"ssh_hosts":[{"id":"rdp","name":"Fixture","host":"example.invalid","rdp":{"enabled":true}}]}"#;

fn host() -> SshRemoteHost {
    serde_json::from_slice::<crate::config::ConfigFile>(RDP)
        .unwrap()
        .ssh_hosts
        .remove(0)
}

#[test]
fn pin_keys_bind_tls_target_and_actual_transport() {
    let direct = host();
    let direct_key = endpoint(&direct, Route::Direct).unwrap();
    let mut changed = direct.clone();
    changed.id = "other".into();
    assert!(endpoint(&changed, Route::Direct).unwrap() != direct_key);
    changed = direct.clone();
    changed.rdp.as_mut().unwrap().port += 1;
    assert!(endpoint(&changed, Route::Direct).unwrap() != direct_key);
    changed = direct.clone();
    changed.rdp.as_mut().unwrap().gateway = "gateway.invalid".into();
    let gateway_key = endpoint(&changed, Route::Gateway).unwrap();
    assert!(gateway_key != direct_key);
    assert!(endpoint(&changed, Route::Direct).is_err());
    changed.rdp.as_mut().unwrap().gateway = "gateway.invalid:443".into();
    assert!(endpoint(&changed, Route::Gateway).unwrap() == gateway_key);
    changed.rdp.as_mut().unwrap().gateway = "different-gateway.invalid".into();
    assert!(endpoint(&changed, Route::Gateway).unwrap() != gateway_key);
    changed = direct.clone();
    changed.rdp.as_mut().unwrap().tunnel_via_ssh = true;
    let first_target = Route::Ssh("127.0.0.1:3389".parse().unwrap());
    let tunneled = endpoint(&changed, first_target).unwrap();
    assert!(tunneled != direct_key && tunneled != gateway_key);
    assert!(endpoint(&changed, Route::Ssh("[::1]:3389".parse().unwrap())).unwrap() != tunneled);
    assert!(endpoint(&changed, Route::Ssh("127.0.0.1:3390".parse().unwrap())).is_err());
    changed.port += 1;
    assert!(endpoint(&changed, first_target).unwrap() != tunneled);
    changed.rdp.as_mut().unwrap().gateway = "gateway.invalid".into();
    assert!(endpoint(&changed, Route::Gateway).is_err());
    assert!(endpoint(&changed, first_target).is_err());
}

#[test]
fn owner_ack_follows_durable_pin_and_no_clobber_refuses_conflicts() {
    let f = Fixture::new(RDP);
    f.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut owner = active_for_save(&f, PHRASE);
    let home = f.root.path();
    let selected = "a".repeat(64);
    let first = TrustReview::stage(&owner, home, "rdp", Route::Direct, &selected).unwrap();
    let before = fs::read(f.active()).unwrap();
    assert!(first
        .confirm(&mut owner, home, Route::Direct, &selected, &"b".repeat(64))
        .is_err());
    assert_eq!(fs::read(f.active()).unwrap(), before);
    let checked = TrustReview::stage(&owner, home, "rdp", Route::Direct, &selected).unwrap();
    checked
        .confirm(&mut owner, home, Route::Direct, &selected, &selected)
        .unwrap();
    let published = fs::read(f.active()).unwrap();
    assert_ne!(published, before);
    drop(owner);
    let mut reopened = active_for_save(&f, PHRASE);
    let physical = Vault::open(&f.active())
        .unwrap()
        .unlock(PHRASE)
        .unwrap()
        .read()
        .unwrap();
    let proof = active_payload::decode(&physical).unwrap();
    let endpoint = endpoint(&host(), Route::Direct).unwrap();
    assert!(proof.authority.rdp_pins.get(&endpoint) == Some(&selected.clone().try_into().unwrap()));

    let repeated = TrustReview::stage(&reopened, home, "rdp", Route::Direct, &selected).unwrap();
    repeated
        .confirm(&mut reopened, home, Route::Direct, &selected, &selected)
        .unwrap();
    let different = "c".repeat(64);
    let conflict = TrustReview::stage(&reopened, home, "rdp", Route::Direct, &different).unwrap();
    assert_eq!(
        conflict
            .confirm(&mut reopened, home, Route::Direct, &different, &different)
            .unwrap_err(),
        CONFLICT
    );
    assert_eq!(fs::read(f.active()).unwrap(), published);
    assert_eq!(fs::read(f.legacy()).unwrap(), RDP);
}

#[test]
fn revisions_reject_wrong_home_noop_rewrites_and_pending_saves() {
    let f = Fixture::new(RDP);
    f.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut owner = active_for_save(&f, PHRASE);
    let home = f.root.path();
    let selected = "a".repeat(64);
    let review = |owner: &ProtectedStartup| {
        TrustReview::stage(owner, home, "rdp", Route::Direct, &selected).unwrap()
    };
    assert!(review(&owner)
        .confirm(
            &mut owner,
            Fixture::new(RDP).root.path(),
            Route::Direct,
            &selected,
            &selected
        )
        .is_err());
    let old_session = review(&owner);
    drop(owner);
    owner = active_for_save(&f, PHRASE);
    assert!(old_session
        .confirm(&mut owner, home, Route::Direct, &selected, &selected)
        .is_err());
    let stale = review(&owner);
    let unchanged_config = owner.config().unwrap().clone();
    owner.save(&unchanged_config).unwrap();
    let before = fs::read(f.active()).unwrap();
    assert!(stale
        .confirm(&mut owner, home, Route::Direct, &selected, &selected)
        .is_err());
    let stale = review(&owner);
    fs::write(
        f.stage().join(".settings-save-pending"),
        b"unacknowledged fixture",
    )
    .unwrap();
    assert!(stale
        .confirm(&mut owner, home, Route::Direct, &selected, &selected)
        .is_err());
    assert_eq!(fs::read(f.active()).unwrap(), before);
}

#[test]
fn reviewed_tunneled_route_cannot_be_confirmed_after_the_forward_target_changes() {
    let f = Fixture::new(RDP);
    f.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut owner = active_for_save(&f, PHRASE);
    let mut settings = owner.config().unwrap().clone();
    settings.ssh_hosts[0].rdp.as_mut().unwrap().tunnel_via_ssh = true;
    owner.save(&settings).unwrap();
    let before = fs::read(f.active()).unwrap();
    let home = f.root.path();
    let first = Route::Ssh("127.0.0.1:3389".parse().unwrap());
    let other = Route::Ssh("[::1]:3389".parse().unwrap());
    let selected = "a".repeat(64);
    let picked = TrustReview::stage(&owner, home, "rdp", first, &selected).unwrap();
    assert!(picked
        .confirm(&mut owner, home, other, &selected, &selected)
        .is_err());
    assert_eq!(fs::read(f.active()).unwrap(), before);
}
