//! Regression tests for attachment and resource identity checks.

use super::*;
use super::actions::valid_name;

fn network(name: &str) -> Network {
    serde_json::from_value(serde_json::json!({
        "id":"a".repeat(64), "name":name, "driver":"bridge", "scope":"local",
        "containers":null
    }))
    .unwrap()
}

#[test]
fn system_and_nonlocal_networks_are_protected() {
    assert!(network("bridge").protected().is_some());
    assert!(network("none").protected().is_some());
    let mut network = network("project_default");
    assert!(network.protected().is_none());
    network.scope = Some("swarm".into());
    assert!(network.protected().is_some());
}

#[test]
fn configured_stopped_containers_are_still_attachments() {
    let network = network("project_default");
    let container: Container = serde_json::from_value(serde_json::json!({
        "id": "b".repeat(64), "name": "/app", "state": "exited", "mode": "project_default",
        "networks": {"project_default": {"NetworkID": network.id}}
    }))
    .unwrap();
    let containers = [container];
    assert!(containers[0].supports_connect());
    let list = attachments(&network, &containers);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "app");
    assert!(list[0].endpoint.is_none());
}

#[test]
fn a_network_name_is_used_only_when_the_id_is_empty() {
    let network = network("project_default");
    let row = r#"{"id":"app","name":"/app","state":"exited","mode":"bridge","networks":{
        "project_default":{"NetworkID":""},"other":{"NetworkID":"different"}
    }}"#;
    let container: Container = serde_json::from_str(row).unwrap();
    assert!(container.uses(&network));
    let changed: Container = serde_json::from_str(&row.replace(r#":"""#, r#":"new""#)).unwrap();
    assert!(!changed.uses(&network));
}

#[test]
fn network_editing_allows_created_and_exited_but_blocks_transitions() {
    for state in ["created", "running", "exited"] {
        assert!(editable_network_state(state), "{state}");
    }
    for state in ["paused", "restarting", "removing", "dead", "Unknown"] {
        assert!(!editable_network_state(state), "{state}");
    }
}

#[test]
fn network_names_cannot_be_cli_flags() {
    assert!(valid_name("app_bridge"));
    assert!(!valid_name("--force"));
    assert!(!valid_name("a b"));
}

#[test]
fn network_attachment_inventory_requires_every_requested_container() {
    let id = "b".repeat(64);
    let row = serde_json::json!({
        "id": id, "name": "/app", "state": "exited", "mode": "bridge", "networks": null
    }).to_string();
    let partial = serde_json::json!({"id":id, "name":"/app", "state":"exited", "mode":"bridge"});
    assert!(checked_containers(&partial.to_string(), &[id.clone()]).is_err());
    assert!(checked_containers(&row, &[id.clone()]).is_ok());
    assert!(checked_containers("", &[id.clone()]).is_err());
    assert!(checked_containers(&format!("{row}\n{row}"), &[id]).is_err());
}

#[test]
fn malformed_network_references_cannot_prove_non_use() {
    let id = "b".repeat(64);
    let check = |name: &str, network: &str| {
        let row = serde_json::json!({
            "id": id, "name": "/app", "state": "exited", "mode": "bridge",
            "networks": { (name): { "NetworkID": network } }
        });
        checked_containers(&row.to_string(), std::slice::from_ref(&id)).is_ok()
    };
    assert!(check("app", ""));
    assert!(check("app", &"a".repeat(64)));
    assert!(!check("", ""));
    assert!(!check("app", "abcd"));
    assert!(!check("app", &"A".repeat(64)));
}

#[test]
fn batched_network_details_must_match_the_resource_list() {
    let separator = crate::docker::inventory::LIST_SEPARATOR;
    let id = "a".repeat(64);
    let listed = serde_json::json!(id);
    let mut row = serde_json::json!({"id": id, "name": "fixture", "driver": "bridge"});
    assert!(checked_network_snapshot(&format!("{listed}\n{separator}{row}\n")).is_err());
    row["containers"] = serde_json::Value::Null;
    assert_eq!(checked_network_snapshot(&format!("{listed}\n{separator}{row}\n")).unwrap().len(), 1);
    assert!(checked_network_snapshot(&format!("{listed}\n{separator}")).is_err());
    assert!(checked_network_snapshot(&format!("{separator}{row}\n")).is_err());
    assert!(checked_network_snapshot(&format!("{listed}\n{separator}{row}\n{row}\n")).is_err());
    assert!(checked_network_snapshot(&format!("\n{separator}")).unwrap().is_empty());
}

#[test]
fn hiding_networks_restarts_interrupted_inventory_without_clearing_selection() {
    let (send, receiver) = std::sync::mpsc::channel();
    let id = "a".repeat(64);
    let mut networks = Networks {
        pending: Some(Read::from_receiver(receiver)),
        refreshed: Some((Instant::now(), 0)),
        selected: Some(id.clone()),
        ..Default::default()
    };
    networks.pause_reads();
    assert!(send.send(Err("fixture".into())).is_err());
    assert!(networks.refreshed.is_none());
    assert_eq!(networks.selected, Some(id));
}

#[test]
fn attachment_counts_match_details_without_counting_the_same_container_twice() {
    let id = "a".repeat(64);
    let first = "b".repeat(64);
    let network: Network = serde_json::from_value(serde_json::json!({
        "id": id, "name": "app_net", "driver": "bridge",
        "containers": { (first.clone()): { "Name": "app" }, "unknown": { "Name": "legacy" } }
    })).unwrap();
    let container = |id: String, networks| {
        serde_json::from_value::<Container>(serde_json::json!({
            "id": id, "name": "/app", "state": "exited", "mode": "app_net", "networks": networks
        })).unwrap()
    };
    let containers = [
        container(first, serde_json::json!({"app_net": {"NetworkID": id}, "alias": {"NetworkID": id}})),
        container("c".repeat(64), serde_json::json!({"app_net": {"NetworkID": ""}})),
        container("d".repeat(64), serde_json::json!({"app_net": {"NetworkID": "e".repeat(64)}})),
    ];
    let counts = attachment_counts(std::slice::from_ref(&network), &containers);
    assert_eq!(counts[&network.id], 3);
    assert_eq!(counts[&network.id], attachments(&network, &containers).len());
}
