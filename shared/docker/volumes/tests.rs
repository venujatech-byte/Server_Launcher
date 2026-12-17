//! Regression tests for attachment and resource identity checks.

use super::*;

#[test]
fn a_volume_snapshot_requires_complete_attachment_data() {
    let mut index = HashMap::new();
    assert!(verified_attachments("", &["missing"], &mut index).is_err());
    assert!(verified_attachments("", &[] as &[&str], &mut index).is_ok());
    let mut row = serde_json::json!({"id":"id","name":"/db","state":"exited"});
    assert!(verified_attachments(&row.to_string(), &["id"], &mut index).is_err());
    for name in ["", "pgdata ", "pgdata\n", "--force"] {
        row["mounts"] = serde_json::json!([{"Type":"volume","Name":name,"Destination":"/data","RW":true}]);
        assert!(verified_attachments(&row.to_string(), &["id"], &mut index).is_err());
    }
    row["mounts"] = serde_json::Value::Null;
    assert!(verified_attachments(&row.to_string(), &["id"], &mut index).is_ok());
}
use super::actions::same_identity;

#[test]
fn stopped_container_mounts_count_and_bind_mounts_do_not() {
    let container: Container = serde_json::from_value(serde_json::json!({
        "id": "a".repeat(64),
        "name": "/db",
        "state": "exited",
        "mounts": [
            {"Type":"volume","Name":"pgdata","Destination":"/data","RW":true},
            {"Type":"bind","Destination":"/other","RW":false}
        ]
    }))
    .unwrap();
    let mut index = HashMap::new();
    add_attachments(&mut index, container).unwrap();
    assert_eq!(index.len(), 1);
    assert_eq!(attachment_names(&index["pgdata"]), "db");
    assert_eq!(index["pgdata"][0].state, "exited");
    assert!(index["pgdata"][0].writable);
    assert_eq!(index["pgdata"][0].destination, "/data");
    let mut inventory = Inventory { rows: vec![], attachments: Ok(index) };
    assert_eq!(inventory.attachments_for("pgdata").unwrap().len(), 1);
    assert!(inventory.attachments_for("other").unwrap().is_empty());
    inventory.attachments = Err("incomplete".into());
    assert!(inventory.attachments_for("pgdata").is_none());
}

#[test]
fn volume_name_is_an_explicit_operand() {
    assert!(valid_name("pgdata_1"));
    assert!(!valid_name("--force"));
    assert!(!valid_name("/path/to/data"));
}

#[test]
fn a_recreated_volume_is_not_the_prior_volume() {
    let first: Details = serde_json::from_value(serde_json::json!({
        "name": "pgdata", "driver": "local", "created": "first", "size": 12
    }))
    .unwrap();
    let mut other = first.clone();
    other.size = Some(13);
    assert!(same_identity(&first, &other));
    let mut volumes = Volumes::default();
    let inspect = |volume| Ok(Inspection { volume, attachments: vec![] });
    volumes.accept_inspection(inspect(first.clone()));
    volumes.form = Some(Form::Remove(first.clone()));
    assert!(volumes.removal_blocker(false).is_none());
    volumes.list_error = Some("disconnected".into());
    assert!(volumes.removal_blocker(false).is_some());
    volumes.list_error = None;
    volumes.measured = Some(Ok(crate::docker::parse_formatted_bytes("1MB")));
    volumes.accept_inspection(inspect(other.clone()));
    assert!(volumes.measured.is_some());
    let (send, pending) = std::sync::mpsc::channel();
    volumes.measure = Some(Read::from_receiver(pending));
    volumes.accept_inspection(Err("unavailable".into()));
    assert!(volumes.measured.is_none());
    assert!(send.send(Err("late".into())).is_err());
    other.created = Some("later".into());
    assert!(!same_identity(&first, &other));
    volumes.accept_inspection(inspect(other));
    assert!(volumes.removal_blocker(false).is_some());
}

#[test]
fn a_volume_list_completed_while_stale_does_not_launch_inspection() {
    let engine = Engine::Local(crate::docker::EngineTarget::new("fixture").unwrap());
    let (send, pending) = std::sync::mpsc::channel();
    send.send(Ok(Inventory {
        rows: vec![Volume { name: "fixture-data".into(), driver: "local".into() }],
        attachments: Ok(HashMap::new()),
    })).unwrap();
    let mut volumes = Volumes {
        target: Some(engine.job_target()),
        pending: Some(Read::from_receiver(pending)),
        selected: Some("fixture-data".into()),
        ..Default::default()
    };
    let mut queue = JobQueue::default();
    let context = egui::Context::default();
    let _ = context.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            volumes.render(ui, &engine, "Fixture", 0, &mut queue, true, None);
        });
    });
    assert_eq!(volumes.current.as_ref().unwrap().rows.len(), 1);
    assert!(volumes.inspecting.is_none());
}

#[test]
fn hiding_volumes_discards_pending_reads_and_keeps_the_last_measurement() {
    let (inventory, pending) = std::sync::mpsc::channel();
    let (inspection, inspecting) = std::sync::mpsc::channel();
    let (measurement, measure) = std::sync::mpsc::channel();
    let mut volumes = Volumes {
        pending: Some(Read::from_receiver(pending)),
        inspecting: Some(Read::from_receiver(inspecting)),
        measure: Some(Read::from_receiver(measure)),
        refreshed: Some((Instant::now(), 0)),
        measured: Some(Ok(crate::docker::parse_formatted_bytes("1MB"))),
        ..Default::default()
    };
    volumes.pause_reads();
    assert!(inventory.send(Err("fixture".into())).is_err());
    assert!(inspection.send(Err("fixture".into())).is_err());
    assert!(measurement.send(Ok(crate::docker::parse_formatted_bytes("2MB"))).is_err());
    assert!(volumes.refreshed.is_none());
    assert!(volumes.resume_inspection);
    assert_eq!(volumes.measured, Some(Ok(crate::docker::parse_formatted_bytes("1MB"))));
}
