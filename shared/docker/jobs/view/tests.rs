//! Exercises read-only reconciliation with controlled inventory responses.

use super::*;
use super::reconcile::{observe, unavailable};

#[test]
fn reconciliation_uses_exact_read_only_volume_inventory() {
    let presence = observe(&Probe::Volume("data".into()), |operation, args| {
        assert_eq!(operation, "volume");
        assert_eq!(
            args,
            ["ls", "--filter", "name=data", "--format", "{{json .Name}}"]
        );
        Ok("\"data-backup\"\n".into())
    })
    .unwrap();
    assert_eq!(presence, "Volume is absent.");
}

#[test]
fn malformed_resources_cannot_confirm_an_outcome() {
    let name = Probe::Volume("data".into());
    let id = Probe::Network("a".repeat(64));
    assert_eq!(observe(&name, |_, _| Ok("\"data\"\n\"\"".into())), Err(unavailable()));
    assert_eq!(observe(&id, |_, args| {
        assert!(args.contains(&"--no-trunc"));
        Ok(r#""abc""#.into())
    }), Err(unavailable()));
}

#[test]
fn a_failed_inventory_is_not_reported_as_absence() {
    assert_eq!(
        observe(&Probe::NetworkName("app".into()), |_, _| Err(
            "broken SSH".into()
        )),
        Err(unavailable())
    );
}

#[test]
fn reconciliation_checks_id_shaped_network_names_by_name() {
    let name = "a".repeat(64);
    let result = observe(&Probe::NetworkName(name.clone()), |operation, args| {
        assert_eq!(operation, "network");
        assert!(args.contains(&"{{json .Name}}"));
        assert!(args.contains(&format!("name={name}").as_str()));
        Ok(serde_json::to_string(&name).unwrap())
    });
    assert_eq!(result.as_deref(), Ok("Network is present."));
}

#[test]
fn disconnect_discards_pending_outcome_checks_without_losing_prior_observations() {
    let engine = Engine::Local(crate::docker::EngineTarget::new("fixture").unwrap());
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut view = JobsView { check_revision: Some(0), ..Default::default() };
    view.connection = Some((engine.job_target(), 1));
    let check = view.checks.entry(1).or_default();
    check.pending = Some(Read::from_receiver(receiver));
    check.result = Some((SystemTime::now(), "prior observation".into()));

    view.disconnected();
    assert!(sender.send(Ok("late reply".into())).is_err());
    assert!(view.checks[&1].pending.is_none());
    assert_eq!(view.checks[&1].result.as_ref().unwrap().1, "prior observation");
}

#[test]
fn engine_recheck_requires_a_json_version() {
    let check = |output: &str| observe(&Probe::Engine, |operation, args| {
        assert_eq!(operation, "info");
        assert_eq!(args, ["--format", "{{json .ServerVersion}}"]);
        Ok(output.into())
    });
    assert!(check(r#""28.0.0""#).is_ok());
    for invalid in ["", "28.0.0", "null", r#"" ""#, r#""version" "extra""#] {
        assert_eq!(check(invalid), Err(unavailable()));
    }
}

#[test]
fn hiding_jobs_only_reschedules_interrupted_checks() {
    let mut view = JobsView { check_revision: Some(0), ..Default::default() };
    let (sender, receiver) = std::sync::mpsc::channel();
    view.checks.entry(1).or_default().epoch = 7;
    let pending = view.checks.entry(2).or_default();
    pending.epoch = 7;
    pending.pending = Some(Read::from_receiver(receiver));
    view.pause_reads();
    assert!(sender.send(Ok("late".into())).is_err());
    assert_eq!(view.checks[&1].epoch, 7);
    assert_eq!(view.checks[&2].epoch, 0);
    assert!(view.check_revision.is_none());
}

#[test]
fn ambiguous_container_records_do_not_confirm_an_outcome() {
    let output = r#"{"ID":"id","Names":"app","State":"running","State":"dead"}"#;
    assert_eq!(
        observe(&Probe::Container("id".into()), |_, _| Ok(output.into())),
        Err(unavailable())
    );
}

#[test]
fn outcome_requires_an_unambiguous_container_identity() {
    let id = "a".repeat(64);
    let row = serde_json::json!({"ID":id, "Names":"/db", "State":"running"}).to_string();
    let check = |output: String| observe(&Probe::ContainerName("db".into()), |_, args| {
        assert!(args.contains(&"--no-trunc"));
        assert!(args.last().unwrap().contains("json .State"));
        Ok(output.clone())
    });
    assert_eq!(check(row.clone()).as_deref(), Ok("Container state: running."));
    assert_eq!(check(format!("{row}\n{row}")), Err(unavailable()));
    assert_eq!(check(row.replace(&id, "short")), Err(unavailable()));
}

#[test]
fn job_rows_follow_machine_and_history_changes() {
    let mut queue = JobQueue::default();
    queue.record_engine_restart("first".into(), Some("first-id"), SystemTime::now(), Ok("ready"));
    queue.record_engine_restart("second".into(), Some("second-id"), SystemTime::now(), Err("failed"));
    let mut history = list::History::default();
    history.refresh(&queue, "first");
    assert_eq!(history.rows[Filter::Done as usize], [0]);
    history.refresh(&queue, "second");
    assert!(history.rows[Filter::Done as usize].is_empty());
    assert_eq!(history.rows[Filter::Failed as usize], [0]);
    assert_eq!(history.entries[0].0, 1);
    history.selected = Some(0);
    queue.record_engine_restart("second".into(), Some("second-id"), SystemTime::now(), Ok("newer"));
    history.refresh(&queue, "second");
    assert_eq!(history.selected, Some(1));
    queue.clear_finished("first");
    history.refresh(&queue, "second");
    assert_eq!(history.entries[history.selected.unwrap()].0, 0);
    queue.clear_finished("second");
    history.refresh(&queue, "second");
    assert!(history.selected.is_none());
    assert!(history.entries.is_empty() && history.rows.iter().all(Vec::is_empty));
}
