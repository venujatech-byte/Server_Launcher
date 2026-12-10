//! Regression tests for attachment and resource identity checks.

use super::*;

#[test]
fn a_volume_snapshot_requires_complete_attachment_data() {
    let mut index = HashMap::new();
    assert!(verified_attachments("", &["missing"], &mut index).is_err());
    assert!(verified_attachments("", &[], &mut index).is_ok());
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
            {"Type":"bind","Name":"","Destination":"/other","RW":false}
        ]
    }))
    .unwrap();
    let mut index = HashMap::new();
    add_attachments(&mut index, container).unwrap();
    assert_eq!(index.len(), 1);
    assert_eq!(attachment_names(&index["pgdata"]), "db");
    assert_eq!(index["pgdata"][0].state, "exited");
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
    other.created = Some("later".into());
    assert!(!same_identity(&first, &other));
}
