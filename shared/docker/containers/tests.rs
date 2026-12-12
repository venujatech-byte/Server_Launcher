//! Regression coverage for container port and mount details.

use super::backend::{mount_details, public_summary};

#[test]
fn public_badge_matches_non_loopback_published_bindings() {
    assert!(public_summary("127.0.0.1:8080->80/tcp, [::]:8443->443/tcp"));
    assert!(public_summary("0.0.0.0:3000->3000/tcp"));
    assert!(public_summary("192.0.2.4:8080->80/tcp"));
    assert!(public_summary("[2001:db8::1]:8080->80/tcp"));
    assert!(!public_summary("[::1]:8080->80/tcp"));
    assert!(!public_summary("127.0.0.1:8080->80/tcp, 5432/tcp"));
}

#[test]
fn mount_details_show_engine_paths_and_access() {
    let bind =
        serde_json::json!({"Type":"bind","Source":"/srv/site","Destination":"/app","RW":false});
    assert_eq!(
        mount_details(&bind),
        ("/srv/site → /app".to_owned(), "bind", "read-only")
    );
    let volume = serde_json::json!({"Type":"volume","Name":"site_data","Source":"/var/lib/docker/volumes/site_data/_data","Destination":"/data","RW":true});
    assert_eq!(
        mount_details(&volume),
        ("site_data → /data".to_owned(), "volume", "read/write")
    );
}

#[test]
fn a_container_list_completed_while_stale_does_not_launch_inspection() {
    use super::{Containers, Engine, Read};
    use crate::docker::{jobs::JobQueue, lifecycle::Lifecycle, EngineTarget};
    let engine = Engine::Local(EngineTarget::new("fixture").unwrap());
    let id = "a".repeat(64);
    let row = serde_json::from_value(serde_json::json!({
        "ID": id, "Names": "fixture", "Image": "fixture:latest", "State": "exited"
    })).unwrap();
    let (send, inventory) = std::sync::mpsc::channel();
    send.send(Ok(vec![row])).unwrap();
    let mut containers = Containers {
        selected: Some(id),
        inventory: Some(Read::from_receiver(inventory)),
        ..Default::default()
    };
    let mut lifecycle = Lifecycle::default();
    let mut queue = JobQueue::default();
    let context = egui::Context::default();
    let _ = context.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            containers.render(ui, &engine, 0, &mut lifecycle, &mut queue, "Fixture", true, None);
        });
    });
    assert_eq!(containers.rows.len(), 1);
    assert!(containers.detail.is_none());
}

#[test]
fn hiding_containers_discards_pending_details_and_keeps_the_cached_overview() {
    use super::{Containers, Read};
    let (sender, receiver) = std::sync::mpsc::channel();
    let details = serde_json::json!({"Name":"/fixture"});
    let mut containers = Containers {
        detail: Some(Read::from_receiver(receiver)),
        overview: Some(Ok(details.clone())),
        row_review: Some(super::Action::Start),
        ..Default::default()
    };
    containers.pause_reads();
    assert!(sender.send(Ok(details.clone())).is_err());
    assert!(containers.resume_detail);
    assert!(containers.row_review.is_none());
    assert_eq!(containers.overview, Some(Ok(details)));
}

#[test]
fn cached_ports_preserve_protocol_and_exposure() {
    let row: super::backend::Container = serde_json::from_value(serde_json::json!({
        "ID":"test", "Names":"web", "Image":"test", "State":"running",
        "Ports":"[::]:80->80/tcp, 127.0.0.1:53->53/udp, 443/tcp"
    })).unwrap();
    assert_eq!(row.scope(), (true, Some("Public binding")));
    assert_eq!(row.port_text(), "[::]:80 → 80, 127.0.0.1:53 → 53/udp, 443/tcp");
    assert!(std::ptr::eq(row.port_text(), row.port_text()));
}
