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
