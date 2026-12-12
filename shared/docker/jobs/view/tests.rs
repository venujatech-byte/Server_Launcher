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
    let mut view = JobsView::default();
    view.connection = Some((engine.job_target(), 1));
    let check = view.checks.entry(1).or_default();
    check.pending = Some(Read::from_receiver(receiver));
    check.result = Some((SystemTime::now(), "prior observation".into()));

    view.disconnected();
    assert!(sender.send(Ok("late reply".into())).is_err());
    assert!(view.checks[&1].pending.is_none());
    assert_eq!(view.checks[&1].result.as_ref().unwrap().1, "prior observation");
}
