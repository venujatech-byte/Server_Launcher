//! Regression tests for Compose scope, cancellation, and removal options.

use super::backend::docker;
use super::preflight::{same_project, valid_resource_name};
use super::*;

fn project() -> (Engine, Project) {
    (
        Engine::Local(crate::docker::EngineTarget::new("default").unwrap()),
        Project {
            name: "fixture".into(),
            directory: "/srv/fixture".into(),
            files: vec![
                "/srv/fixture/compose.yml".into(),
                "/srv/fixture/override.yml".into(),
            ],
        },
    )
}

#[test]
fn compose_completion_is_consumed_once_on_the_correct_engine() {
    let (engine, project) = project();
    let mut queue = JobQueue::default();
    queue.record_engine_restart("fixture".into(), None, std::time::SystemTime::now(), Ok("done"));
    let job = queue.records().back().unwrap().clone();
    let target = job.snapshot().target;
    let mut actions = Actions::default();
    actions.records.entry(target.clone()).or_default()
        .insert(project, Record { job, pending: true });
    assert!(!actions.tick(&engine.job_target()));
    assert!(actions.tick(&target));
    assert!(!actions.tick(&target));
}

#[test]
fn down_preserves_data_without_explicit_options() {
    let (engine, project) = project();
    let command = docker(&engine, &project, Action::Down, &Options::default());
    assert!(command.argv().ends_with(&[
        "down".into(),
        "--volumes=false".into(),
        "--remove-orphans=false".into()
    ]));
    let options = Options {
        volumes: true,
        orphans: true,
        reuse: false,
    };
    let command = docker(&engine, &project, Action::Down, &options);
    assert!(command.argv().ends_with(&[
        "down".into(),
        "--volumes=true".into(),
        "--remove-orphans=true".into()
    ]));
}

#[test]
fn closing_confirmation_discards_its_pending_resource_check() {
    let (_, project) = project();
    let (send, check) = std::sync::mpsc::channel();
    let mut actions = Actions {
        confirm: Some(Confirm {
            action: Action::Down,
            project,
            effective_digest: [0; 32],
            check: Some(Read::from_receiver(check)),
            result: None,
            options: Options::default(),
            error: None,
        }),
        ..Default::default()
    };
    actions.close();
    assert!(actions.confirm.is_none());
    assert!(send.send(Err("fixture".into())).is_err());
}

#[test]
fn down_requires_concrete_resource_names() {
    assert!(valid_resource_name("fixture_data"));
    assert!(!valid_resource_name("${VOLUME_NAME}"));
}

#[test]
fn compose_name_match_alone_does_not_allow_mutation() {
    let (engine, project) = project();
    assert!(same_project(
        &engine,
        &project,
        "/srv/fixture/",
        "/srv/fixture/compose.yml,/srv/fixture/override.yml"
    ));
    assert!(!same_project(
        &engine,
        &project,
        "/srv/other",
        "/srv/fixture/compose.yml,/srv/fixture/override.yml"
    ));
    assert!(!same_project(
        &engine,
        &project,
        "/srv/fixture",
        "/srv/fixture/override.yml,/srv/fixture/compose.yml"
    ));
    assert!(!same_project(&engine, &project, "/srv/fixture", ""));
    let files = project.files.join(",");
    assert!(!same_project(&engine, &project, "/srv/fixture", &format!("{files},extra")));
    assert!(!same_project(&engine, &project, "/srv/fixture", &project.files[0]));
}

#[test]
fn managed_names_must_be_absent_or_uniquely_owned() {
    let check = |all: &[String], owned: &[String]| {
        preflight::verify_ownership("network", "app", all, owned)
    };
    let one = ["app".into()];
    let duplicates = ["app".into(), "app".into()];
    assert!(check(&[], &[]).is_ok());
    assert!(check(&one, &one).is_ok());
    assert!(check(&one, &[]).is_err());
    assert!(check(&[], &one).is_err());
    assert!(check(&duplicates, &duplicates).is_err());
    assert!(check(&duplicates, &one).is_err());
    assert!(check(&["app".into(), "other".into(), "other".into()], &one).is_ok());
}

#[test]
fn closed_logs_skip_project_identity_reads() {
    let (engine, project) = project();
    let cancel = std::sync::atomic::AtomicBool::new(true);
    assert_eq!(logs_command(&engine, &project, true, &cancel).unwrap_err(), "Log request canceled.");
}
