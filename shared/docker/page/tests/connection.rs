//! Verify connection recovery, target isolation and Docker credential lifetimes.

use super::*;
use crate::docker::{page::connection::{probe_access, AccessCheck}, sudo::Access};

#[test]
fn leaving_docker_cancels_the_pending_probe_and_requests_a_new_check() {
    use std::sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc};
    let (_sender, result) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut page = DockerPage {
        sudo_prompt: true,
        sudo_input: Zeroizing::new("unsubmitted".into()),
        pending: Some(PendingProbe { result, cancel: Arc::clone(&cancel) }),
        ..Default::default()
    };
    page.stop_events();
    assert!(page.hidden);
    page.stop_events();
    assert!(page.sudo_input.is_empty());
    assert!(!page.sudo_prompt);
    assert!(cancel.load(Ordering::Acquire));
    assert!(page.pending.is_none());
    assert!(page.recheck);
}

#[test]
fn only_the_selected_target_restores_its_cached_inventory() {
    let mut page = DockerPage { target: "first".into(), ..Default::default() };
    let engine = |socket| Engine::Local(crate::docker::EngineTarget::endpoint(socket).unwrap());
    page.apply_connection(Connection::Online("first".into(), engine("unix:///first")));
    page.switch_inventory("second".into());
    assert!(page.connection.is_none());
    page.apply_connection(Connection::Online("second".into(), engine("unix:///second")));
    page.switch_inventory("first".into());
    assert!(matches!(&page.connection, Some(Connection::Online(label, _)) if label == "first"));
    assert!(page.events.is_none());
    page.apply_connection(Connection::Online("replacement".into(), engine("unix:///replacement")));
    assert!(matches!(&page.connection, Some(Connection::Online(label, _)) if label == "replacement"));
}

#[test]
fn a_failed_refresh_keeps_only_the_current_verified_snapshot_read_only() {
    let mut page = DockerPage { target: "first".into(), ..Default::default() };
    let engine = Engine::Local(crate::docker::EngineTarget::endpoint("unix:///fixture").unwrap());
    page.apply_connection(Connection::Online("verified".into(), engine));
    page.apply_connection(Connection::Unavailable("SSH unavailable", "Connection lost".into()));
    assert!(matches!(&page.connection, Some(Connection::Online(label, _)) if label == "verified"));
    assert_eq!(page.probe_failure.as_ref().map(|(label, _)| *label), Some("SSH unavailable"));
    assert!(page.events.is_none());
    page.switch_inventory("second".into());
    assert!(page.connection.is_none());
    assert!(page.probe_failure.is_none());
    page.switch_inventory("first".into());
    assert!(matches!(&page.connection, Some(Connection::Online(..))));
    page.apply_connection(Connection::SocketDenied);
    assert!(matches!(&page.connection, Some(Connection::SocketDenied)));
    assert!(page.verified_at.is_none());
}

#[test]
fn removing_an_ssh_profile_drops_its_cached_docker_secret() {
    let host = crate::remote::parse_ssh_config_str("Host fixture\n HostName example.invalid\n User deploy\n",
        std::path::Path::new("/home/testuser")).remove(0);
    let remote = crate::docker::ssh_engine::profile_binding(&host);
    let mut page = DockerPage { target: remote.clone(), ..Default::default() };
    page.verified_at = Some(Instant::now());
    for key in [remote, "local".into()] {
        page.sudo_passwords.insert(key, Secret::new(Zeroizing::new("fixture only".into())).unwrap());
    }
    page.retain_ssh_profiles(std::slice::from_ref(&host));
    assert!(page.sudo_password(Some(&host)).is_some());
    page.retain_ssh_profiles(&[]);
    assert!(page.sudo_password(Some(&host)).is_none());
    assert!(page.sudo_password(None).is_some());
    assert!(page.target.is_empty());
    assert!(page.verified_at.is_none());
}

#[cfg(unix)]
#[test]
fn docker_ssh_queries_reuse_the_profile_socket_until_eviction() {
    let host = crate::remote::parse_ssh_config_str("Host fixture\n HostName example.invalid\n User deploy\n",
        std::path::Path::new("/home/testuser")).remove(0);
    let mut page = DockerPage::default();
    let path = page.ssh_query(Some(&host)).path().unwrap();
    assert_eq!(page.ssh_query(Some(&host)).path().unwrap(), path);
    page.retain_ssh_profiles(&[]);
    assert!(!path.parent().unwrap().exists());
    assert_ne!(page.ssh_query(Some(&host)).path().unwrap(), path);
}

#[test]
fn reconnect_replaces_only_the_selected_ssh_session() {
    let host = crate::remote::parse_ssh_config_str("Host fixture\n HostName example.invalid\n User deploy\n",
        std::path::Path::new("/home/testuser")).remove(0);
    let mut other = host.clone();
    other.id.push_str("-other");
    other.host = "other.invalid".into();
    let mut page = DockerPage { target: crate::docker::ssh_engine::profile_binding(&host), ..Default::default() };
    let old = page.ssh_query(Some(&host));
    let unrelated = page.ssh_query(Some(&other));
    page.apply_connection(Connection::Unavailable("SSH unavailable", "Timeout".into()));
    page.reconnect_ssh(&host);
    assert!(page.recheck);
    assert_eq!(page.ssh_query(Some(&other)).path(), unrelated.path());
    let new = page.ssh_query(Some(&host));
    #[cfg(unix)]
    assert_ne!(old.path(), new.path());
    #[cfg(not(unix))]
    assert!(old.path().is_none() && new.path().is_none());
    assert_eq!(page.ssh_query(Some(&host)).path(), new.path());
}

#[test]
fn sudo_is_attempted_only_after_docker_socket_denial() {
    let mut attempts = Vec::new();
    let (result, required) = probe_access(true, AccessCheck::default(), |access| {
        attempts.push(access.clone());
        match access {
            Access::Direct => Connection::SocketDenied,
            _ => Connection::SudoPassword("Required".into()),
        }
    });
    assert_eq!(attempts, [Access::Direct, Access::Sudo]);
    assert!(required && matches!(result, Connection::SudoPassword(_)));

    attempts.clear();
    let (_, required) = probe_access(true, AccessCheck::default(), |access| {
        attempts.push(access);
        Connection::Unavailable("Engine unavailable", "Daemon stopped".into())
    });
    assert_eq!(attempts, [Access::Direct]);
    assert!(!required);
}

#[test]
fn dockerize_only_opens_the_latest_requested_review() {
    let mut page = DockerPage { target: "local".into(), ..Default::default() };
    let existing = || ExistingBuildHandoff {
        machine: "local".into(), binding: None, directory: "/project".into(),
        image: "app:dev".into(), upload: false, compose_file: None,
    };
    let image = || BuiltImageHandoff {
        machine: "local".into(), binding: None,
        target: Engine::Local(crate::docker::EngineTarget::endpoint("unix:///fixture").unwrap()).job_target(),
        id: format!("sha256:{}", "a".repeat(64)), tag: "app:dev".into(), action: ImageHandoff::Push,
    };
    page.queue_image_handoff(image());
    page.queue_existing_build(existing());
    assert!(page.dockerize_handoff.is_none() && page.dockerize_existing.is_some());
    page.queue_image_handoff(image());
    assert!(page.dockerize_existing.is_none() && page.dockerize_handoff.is_some());
    assert!(page.recheck);
    assert_eq!(page.target, "local");
    page.stop_events();
    assert!(page.dockerize_handoff.is_none() && page.dockerize_existing.is_none());
}
