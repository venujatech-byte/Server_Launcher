use super::super::cold_startup::protected_rdp_authority_proof::{endpoint, Route};
use super::super::cold_startup::protected_rdp_broker_proof::{ChildPins, OwnedBroker};
use super::{active_for_save, Fixture, ProtectedStartup, PHRASE};
use crate::remote_desktop::trust::{
    certificate_fixtures::test_only_always_through_store, PinStore,
};
use launcher_core::vault::profile::ProtectedProfileSession;
use std::{
    fs,
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixDatagram,
    },
    process::{Command, Stdio},
};

const RAW: &[u8] = br#"{"servers":[],"ssh_hosts":[{"id":"direct","name":"Synthetic fixture","host":"certificate.invalid","rdp":{"enabled":true}}]}"#;
const CHILD: &str = "app::storage_backup::cold_activation_fixtures::protected_rdp_broker_fixtures::broker_child_fixture";
const MODE: &str = "SL_PRIVATE_PIN_BROKER_TEST";

fn fixture() -> Fixture {
    let f = Fixture::new(RAW);
    f.promote_fixture(PHRASE, PHRASE).unwrap();
    f
}

#[test]
fn owner_rejects_wrong_route_cancelled_or_replayed_review_tickets() {
    use crate::remote_desktop::session::protected_direct::{PinReply, PinRequest, RequestAdmission};
    let profile = fixture();
    let home = profile.root.path();
    let mut owner = active_for_save(&profile, PHRASE);
    let saved = owner.config().unwrap().clone();
    let host = &saved.ssh_hosts[0];
    let mut binding = owner.direct_rdp_launch(home, host, &saved.remote_desktop).unwrap().binding;
    let mut stale = owner.direct_rdp_launch(home, host, &saved.remote_desktop).unwrap().binding;
    let route = binding.scope.clone();
    let fingerprint = "c".repeat(64);
    let before = fs::read(profile.active()).unwrap();
    use crate::remote_desktop::session::protected_direct::Binding;
    let submit = |owner: &mut ProtectedStartup, binding: &mut Binding, request| {
        owner.serve_direct_rdp_review(binding, request, RequestAdmission::fixture_live())
    };

    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Lookup("a".repeat(64))), PinReply::Denied));
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Login(fingerprint.clone())), PinReply::Denied));
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::SshPassword), PinReply::Denied));
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::VncPassword), PinReply::Denied));
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Stage(fingerprint.clone())), PinReply::Denied));
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Lookup(route.clone())), PinReply::Missing));
    let PinReply::Staged(cancelled) = submit(&mut owner, &mut binding, PinRequest::Stage(fingerprint.clone())) else {
        panic!("review was not staged");
    };
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Cancel(cancelled)), PinReply::Cancelled));
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Confirm(cancelled)), PinReply::Denied));
    assert_eq!(fs::read(profile.active()).unwrap(), before);

    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Lookup(route.clone())), PinReply::Missing));
    let PinReply::Staged(accepted) = submit(&mut owner, &mut binding, PinRequest::Stage(fingerprint.clone())) else {
        panic!("review was not staged");
    };
    assert_ne!(cancelled, accepted);
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Confirm(accepted)), PinReply::Saved));
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Confirm(accepted)), PinReply::Denied));
    assert!(matches!(submit(&mut owner, &mut stale, PinRequest::Lookup(route.clone())), PinReply::Denied));
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Lookup(route)), PinReply::Stored(pin) if pin == fingerprint));
    assert_ne!(fs::read(profile.active()).unwrap(), before);
    assert_eq!(fs::read(profile.legacy()).unwrap(), RAW);
}

#[test]
fn expiry_or_retirement_before_dispatch_or_write_never_changes_ciphertext() {
    use crate::remote_desktop::session::protected_direct::{
        dispatch_expired_or_retired_fixture, revoke_write_fixture, PinReply, PinRequest,
        RequestAdmission,
    };
    let profile = fixture();
    let home = profile.root.path();
    let mut owner = active_for_save(&profile, PHRASE);
    let saved = owner.config().unwrap().clone();
    let host = &saved.ssh_hosts[0];
    let before = fs::read(profile.active()).unwrap();
    for expired in [true, false] {
        for before_dispatch in [true, false] {
            let mut binding = owner.direct_rdp_launch(home, host, &saved.remote_desktop)
                .unwrap().binding;
            let lookup = PinRequest::Lookup(binding.scope.clone());
            let admission = RequestAdmission::fixture_live();
            assert!(matches!(owner.serve_direct_rdp_review(&mut binding, lookup, admission), PinReply::Missing));
            let admission = RequestAdmission::fixture_live();
            let PinReply::Staged(ticket) = owner.serve_direct_rdp_review(
                &mut binding, PinRequest::Stage("c".repeat(64)), admission,
            ) else { panic!("live review was not staged"); };
            let request = PinRequest::Confirm(ticket);
            let answer = if before_dispatch {
                dispatch_expired_or_retired_fixture(&mut binding, request, expired,
                    |_, _, _| panic!("a no-longer-owned request was dispatched"))
            } else {
                // Model revocation after dequeue: the real storage-side
                // validator must still refuse immediately before the writer.
                owner.serve_direct_rdp_review(&mut binding, request, revoke_write_fixture(expired))
            };
            assert!(matches!(answer, PinReply::Denied));
            assert_eq!(fs::read(profile.active()).unwrap(), before);
            assert!(owner.config().is_some(), "refusal did not retire healthy storage");
            assert!(matches!(owner.serve_direct_rdp_review(
                &mut binding, PinRequest::Confirm(ticket), RequestAdmission::fixture_live(),
            ), PinReply::Denied));
        }
    }
    drop(owner);
    let mut reopened = active_for_save(&profile, PHRASE);
    let mut binding = reopened.direct_rdp_launch(home, host, &saved.remote_desktop)
        .unwrap().binding;
    let lookup = PinRequest::Lookup(binding.scope.clone());
    assert!(matches!(reopened.serve_direct_rdp_review(
        &mut binding, lookup, RequestAdmission::fixture_live(),
    ), PinReply::Missing));
}

#[test]
fn replacement_requires_observed_current_pin_and_same_live_review() {
    use crate::remote_desktop::session::protected_direct::{
        Binding, PinReply, PinRequest, RequestAdmission,
    };
    let profile = fixture();
    let home = profile.root.path();
    let mut owner = active_for_save(&profile, PHRASE);
    let saved = owner.config().unwrap().clone();
    let host = &saved.ssh_hosts[0];
    let launch = |owner: &ProtectedStartup| {
        owner.direct_rdp_launch(home, host, &saved.remote_desktop).unwrap().binding
    };
    let submit = |owner: &mut ProtectedStartup, binding: &mut Binding, request| {
        owner.serve_direct_rdp_review(binding, request, RequestAdmission::fixture_live())
    };
    let mut binding = launch(&owner);
    let lookup = PinRequest::Lookup(binding.scope.clone());
    let stored = "c".repeat(64);
    let presented = "d".repeat(64);
    assert!(matches!(submit(&mut owner, &mut binding, lookup), PinReply::Missing));
    let PinReply::Staged(initial) =
        submit(&mut owner, &mut binding, PinRequest::Stage(stored.clone()))
    else { panic!("enrollment did not stage"); };
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Confirm(initial)), PinReply::Saved));
    let before = fs::read(profile.active()).unwrap();
    let request = || PinRequest::Replace { previous: stored.clone(), presented: presented.clone() };
    let observed = |owner: &mut ProtectedStartup, binding: &mut Binding, expected: &str| {
        let lookup = PinRequest::Lookup(binding.scope.clone());
        assert!(matches!(submit(owner, binding, lookup), PinReply::Stored(pin) if pin == expected));
    };

    assert!(matches!(submit(&mut owner, &mut binding, request()), PinReply::Denied));
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Lookup("a".repeat(64))), PinReply::Denied));
    assert!(matches!(submit(&mut owner, &mut binding, request()), PinReply::Denied));
    observed(&mut owner, &mut binding, &stored);
    let wrong = PinRequest::Replace { previous: "a".repeat(64), presented: presented.clone() };
    assert!(matches!(submit(&mut owner, &mut binding, wrong), PinReply::Denied));
    observed(&mut owner, &mut binding, &stored);
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Stage(presented.clone())), PinReply::Denied));
    observed(&mut owner, &mut binding, &stored);
    let identical = PinRequest::Replace { previous: stored.clone(), presented: stored.clone() };
    assert!(matches!(submit(&mut owner, &mut binding, identical), PinReply::Denied));
    assert_eq!(fs::read(profile.active()).unwrap(), before);
    observed(&mut owner, &mut binding, &stored);
    let PinReply::Staged(cancelled) = submit(&mut owner, &mut binding, request())
    else { panic!("replacement did not stage for cancellation"); };
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Cancel(cancelled)), PinReply::Cancelled));
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Confirm(cancelled)), PinReply::Denied));
    assert_eq!(fs::read(profile.active()).unwrap(), before);

    observed(&mut owner, &mut binding, &stored);
    let PinReply::Staged(stale) = submit(&mut owner, &mut binding, request())
    else { panic!("replacement did not stage before a generation change"); };
    owner.save(&saved).unwrap();
    let after_save = fs::read(profile.active()).unwrap();
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Confirm(stale)), PinReply::Denied));
    assert_eq!(fs::read(profile.active()).unwrap(), after_save);

    let mut binding = launch(&owner);
    let mut other = launch(&owner);
    observed(&mut owner, &mut binding, &stored);
    let PinReply::Staged(approved) = submit(&mut owner, &mut binding, request())
    else { panic!("replacement did not stage on the fresh generation"); };
    assert!(matches!(submit(&mut owner, &mut other, PinRequest::Confirm(approved)), PinReply::Denied));
    assert_eq!(fs::read(profile.active()).unwrap(), after_save);
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Confirm(approved)), PinReply::Saved));
    assert!(matches!(submit(&mut owner, &mut binding, PinRequest::Confirm(approved)), PinReply::Denied));
    observed(&mut owner, &mut binding, &presented);
    assert_ne!(fs::read(profile.active()).unwrap(), after_save);
    assert_eq!(fs::read(profile.legacy()).unwrap(), RAW);
    drop(owner);
    let mut reopened = active_for_save(&profile, PHRASE);
    let mut binding = launch(&reopened);
    observed(&mut reopened, &mut binding, &presented);
}

fn broker(f: &Fixture, owner: &ProtectedStartup, mode: &str) -> OwnedBroker {
    OwnedBroker::start(owner, f.root.path(), "direct", |peer| {
        Command::new(std::env::current_exe()?)
            .args(["--exact", CHILD, "--nocapture"])
            .env(MODE, mode)
            .stdin(Stdio::from(OwnedFd::from(peer)))
            .spawn()
    })
    .unwrap()
}

#[test]
fn broker_child_fixture() {
    let Ok(mode) = std::env::var(MODE) else {
        return;
    };
    // The clone is close-on-exec; the fixture launches no helpers.
    let inherited = std::io::stdin().as_fd().try_clone_to_owned().unwrap();
    let socket = UnixDatagram::from(inherited);
    assert!(socket.local_addr().unwrap().is_unnamed() && socket.peer_addr().unwrap().is_unnamed());
    let synthetic: crate::config::ConfigFile = serde_json::from_slice(RAW).unwrap();
    let mut host = synthetic.ssh_hosts.into_iter().next().unwrap();
    if mode == "wrong route" {
        host.host = "other.invalid".into();
    }
    let scoped = endpoint(&host, Route::Direct).unwrap();
    let store = ChildPins::new(socket, scoped.into());
    if mode == "duplicate lookup" {
        assert!(store.lookup().unwrap().is_none());
        assert!(store.lookup().is_err());
        return;
    }
    assert_eq!(
        test_only_always_through_store(store, &host.host).is_ok(),
        mode == "saved"
    );
}

#[test]
fn approved_real_verifier_marks_always_only_after_owner_commit_and_reopen() {
    let f = fixture();
    let mut owner = active_for_save(&f, PHRASE);
    let before = fs::read(f.active()).unwrap();
    let mut connected = broker(&f, &owner, "saved");
    connected.lookup(&owner).unwrap();
    let pending = connected.pending(&owner).unwrap();
    let approval = pending.shown.clone();
    assert_eq!(fs::read(f.active()).unwrap(), before);
    connected
        .answer(
            &mut owner,
            pending,
            Some(&approval),
            ProtectedProfileSession::save,
        )
        .unwrap();
    assert!(connected.child().wait().unwrap().success());
    let committed = fs::read(f.active()).unwrap();
    assert_ne!(committed, before);
    assert_eq!(fs::read(f.legacy()).unwrap(), RAW);
    drop(owner);

    let owner = active_for_save(&f, PHRASE);
    let mut reopened = broker(&f, &owner, "saved");
    reopened.lookup(&owner).unwrap();
    assert!(reopened.pending(&owner).is_err());
    assert!(reopened.child().wait().unwrap().success());
    assert_eq!(fs::read(f.active()).unwrap(), committed);
}

#[test]
fn decline_wrong_fingerprint_and_stale_revision_do_not_write() {
    let f = fixture();
    let mut owner = active_for_save(&f, PHRASE);
    for mode in ["decline", "wrong fingerprint", "stale"] {
        let mut connected = broker(&f, &owner, "denied");
        connected.lookup(&owner).unwrap();
        let pending = connected.pending(&owner).unwrap();
        let selected = pending.shown.clone();
        if mode == "stale" {
            let same = owner.config().unwrap().clone();
            owner.save(&same).unwrap();
        }
        let before = fs::read(f.active()).unwrap();
        let wrong = "a".repeat(64);
        let approval = match mode {
            "decline" => None,
            "wrong fingerprint" => Some(wrong.as_str()),
            _ => Some(selected.as_str()),
        };
        assert!(connected
            .answer(&mut owner, pending, approval, |_, _| {
                panic!("invalid review reached the writer")
            })
            .is_err());
        assert!(connected.child().wait().unwrap().success());
        assert_eq!(fs::read(f.active()).unwrap(), before);
    }
}

#[test]
fn writer_failure_does_not_acknowledge_trust_or_keep_the_session_live() {
    let f = fixture();
    let mut owner = active_for_save(&f, PHRASE);
    let before = fs::read(f.active()).unwrap();
    let mut connected = broker(&f, &owner, "denied");
    connected.lookup(&owner).unwrap();
    let pending = connected.pending(&owner).unwrap();
    let approval = pending.shown.clone();
    let mut attempted = false;
    assert!(connected
        .answer(&mut owner, pending, Some(&approval), |_, _| {
            attempted = true;
            Err("injected unconfirmed durable write".into())
        })
        .is_err());
    assert!(attempted && owner.config().is_none());
    assert!(connected.child().wait().unwrap().success());
    assert_eq!(fs::read(f.active()).unwrap(), before);
}

#[test]
fn child_exit_and_another_live_broker_cannot_reuse_a_pending_review() {
    let f = fixture();
    let mut owner = active_for_save(&f, PHRASE);
    let before = fs::read(f.active()).unwrap();
    let mut exited = broker(&f, &owner, "denied");
    exited.lookup(&owner).unwrap();
    let pending = exited.pending(&owner).unwrap();
    exited.child().kill().unwrap();
    let _ = exited.child().wait().unwrap();
    let approval = pending.shown.clone();
    assert!(exited
        .answer(
            &mut owner,
            pending,
            Some(&approval),
            ProtectedProfileSession::save
        )
        .is_err());

    let mut first = broker(&f, &owner, "denied");
    let mut second = broker(&f, &owner, "denied");
    first.lookup(&owner).unwrap();
    second.lookup(&owner).unwrap();
    let not_mine = first.pending(&owner).unwrap();
    let mine = second.pending(&owner).unwrap();
    assert!(second
        .answer(
            &mut owner,
            not_mine,
            Some(&approval),
            ProtectedProfileSession::save
        )
        .is_err());
    assert!(second
        .answer(&mut owner, mine, None, ProtectedProfileSession::save)
        .is_err());
    assert!(second.child().wait().unwrap().success());
    assert_eq!(fs::read(f.active()).unwrap(), before);
}

#[test]
fn an_owned_child_using_the_wrong_endpoint_gets_no_lookup_or_review() {
    let f = fixture();
    let owner = active_for_save(&f, PHRASE);
    let before = fs::read(f.active()).unwrap();
    let mut wrong = broker(&f, &owner, "wrong route");
    assert!(wrong.lookup(&owner).is_err());
    assert!(wrong.pending(&owner).is_err());
    assert!(wrong.child().wait().unwrap().success());
    assert_eq!(fs::read(f.active()).unwrap(), before);
}

#[test]
fn one_session_cannot_replay_its_scope_lookup_instead_of_a_review() {
    let f = fixture();
    let owner = active_for_save(&f, PHRASE);
    let before = fs::read(f.active()).unwrap();
    let mut duplicate = broker(&f, &owner, "duplicate lookup");
    duplicate.lookup(&owner).unwrap();
    assert!(duplicate.pending(&owner).is_err());
    assert!(duplicate.pending(&owner).is_err());
    assert!(duplicate.child().wait().unwrap().success());
    assert_eq!(fs::read(f.active()).unwrap(), before);
}
