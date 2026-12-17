//! Regression coverage for image identifiers and dependency checks.

use super::backend::{validate_id, verified_uses};

#[test]
fn image_details_require_a_full_digest() {
    assert!(validate_id(&format!("sha256:{}", "a".repeat(64))).is_ok());
    assert!(validate_id("sha256:abc").is_err());
    assert!(validate_id("--format").is_err());
}

#[test]
fn image_dependencies_require_exactly_the_requested_containers() {
    let image = format!("sha256:{}", "a".repeat(64));
    let record = |id: &str| serde_json::json!({"id": id, "image": image, "name": "/app"}).to_string();
    let first = record("first");
    let second = record("second");
    for invalid in ["", "sha256:abc", &format!("sha256:{}", "A".repeat(64))] {
        assert!(verified_uses(&first.replace(&image, invalid), &["first"]).is_err());
    }
    assert!(verified_uses(&format!("{second}\n{first}"), &["first", "second"]).is_ok());
    assert!(verified_uses(&first, &["first", "second"]).is_err());
    assert!(verified_uses(&format!("{first}\n{first}"), &["first", "second"]).is_err());
    assert!(verified_uses(&second, &["first"]).is_err());
}

#[test]
fn stale_image_history_does_not_start_an_engine_request() {
    use super::{Engine, Images, Tab};
    use crate::docker::image_actions;
    let engine = Engine::Local(crate::docker::EngineTarget::new("fixture").unwrap());
    let mut images = Images {
        selected: Some((format!("sha256:{}", "a".repeat(64)), "fixture".into(), "latest".into())),
        tab: Tab::History,
        ..Default::default()
    };
    let mut actions = image_actions::ImageActions::default();
    let context = egui::Context::default();
    let _ = context.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            images.details(ui, &engine, &mut actions, true);
        });
    });
    assert!(images.history_pending.is_none());
    assert!(images.inspect_pending.is_none());
}

#[test]
fn hiding_images_discards_pending_reads_and_preserves_cached_details() {
    use super::{Images, Read};
    let (inspect, inspection) = std::sync::mpsc::channel();
    let (history, revisions) = std::sync::mpsc::channel();
    let (inventory, pending) = std::sync::mpsc::channel();
    let details = serde_json::json!({"Id":"fixture"});
    let mut images = Images {
        inspect: Some(Ok(details.clone())),
        pending: Some(Read::from_receiver(pending)),
        updated: Some((std::time::Instant::now(), 0)),
        inspect_pending: Some(Read::from_receiver(inspection)),
        history_pending: Some(Read::from_receiver(revisions)),
        ..Default::default()
    };
    images.pause_reads();
    assert!(inventory.send(Err("fixture".into())).is_err());
    assert!(images.updated.is_none());
    assert!(inspect.send(Ok(details.clone())).is_err());
    assert!(history.send(Ok(Vec::new())).is_err());
    assert_eq!(images.inspect, Some(Ok(details)));
}

#[test]
fn adding_a_tag_invalidates_inspection_but_keeps_image_history() {
    use super::{backend::Image, Images, Inventory, Read};
    let inventory = |tags: &[&str]| Inventory {
        images: tags.iter().map(|tag| Image {
            id: "id".into(),
            repository: "app".into(),
            tag: (*tag).into(),
            size: crate::docker::parse_formatted_bytes("1 MB"),
        }).collect(),
        dependents: None,
    };
    let (sender, pending) = std::sync::mpsc::channel();
    let info = serde_json::json!({"RepoTags":["app:v1"]});
    let mut images = Images {
        selected: Some(("id".into(), "app".into(), "v1".into())),
        current: Some(inventory(&["v1"])),
        inspect: Some(Ok(info.clone())),
        inspect_pending: Some(Read::from_receiver(pending)),
        tag_review: super::mutation::TagReview::new(&info, "app", "v1"),
        history: Some(Ok(vec![])),
        ..Default::default()
    };
    images.reconcile_selection(&inventory(&["v1"]));
    assert!(images.inspect.is_some() && images.tag_review.is_some());
    images.reconcile_selection(&inventory(&["v1", "v2"]));
    assert!(images.inspect.is_none() && images.tag_review.is_none());
    assert!(sender.send(Ok(info)).is_err());
    assert!(images.history.is_some() && images.selected.is_some());
}

#[test]
fn image_inventory_keeps_docker_size_text_and_typed_bytes() {
    let size = |size: &str| serde_json::from_value::<super::backend::Image>(serde_json::json!({
        "ID":"fixture", "Repository":"app", "Tag":"v1", "Size":size
    })).unwrap().size;
    let known = size("1.5 MiB");
    assert_eq!(known.raw, "1.5 MiB");
    assert_eq!(known.value, Some(1_572_864));
    assert_eq!(size("N/A").value, None);
}

#[test]
fn history_masks_the_whole_sensitive_instruction() {
    let rows = super::backend::history_rows(
        r#"{"CreatedSince":"today","CreatedBy":"RUN echo hello"}
{"CreatedSince":"yesterday","CreatedBy":"ENV PASSWORD=\nfixture"}"#.into()
    ).unwrap();
    assert_eq!(rows[0]["CreatedBy"], "RUN echo hello");
    assert_eq!(rows[1]["CreatedSince"], "yesterday");
    assert_eq!(rows[1]["CreatedBy"], "[redacted]");
}

#[test]
fn image_inventory_rejects_partial_digests_but_allows_multiple_tags() {
    let row = |id: &str, tag: &str| serde_json::json!({
        "ID": id, "Repository": "app", "Tag": tag, "Size": "1MB"
    }).to_string();
    let id = format!("sha256:{}", "a".repeat(64));
    let first = row(&id, "v1");
    let rows = |other: &str| super::backend::image_rows(&format!("{first}\n{}", row(other, "latest")));
    assert_eq!(rows(&id).unwrap().len(), 2);
    assert!(rows("sha256:abc").is_err());
}

#[test]
fn dockerize_focus_discards_inventory_started_before_the_build() {
    let (_sender, receiver) = std::sync::mpsc::channel();
    let pending = super::Read::from_receiver(receiver);
    let canceled = pending.cancellation_flag();
    let mut images = super::Images {
        pending: Some(pending),
        selected: Some(("old".into(), "app".into(), "dev".into())),
        inspect: Some(Ok(serde_json::json!({"Id":"old"}))),
        ..Default::default()
    };
    images.focus("new".into(), "app:dev".into());
    assert!(canceled.load(std::sync::atomic::Ordering::Acquire));
    assert!(images.pending.is_none() && images.selected.is_none() && images.inspect.is_none());
    assert_eq!(images.focus, Some(("new".into(), "app:dev".into())));
}

#[test]
fn dockerize_focus_prefers_the_requested_tag_among_shared_image_ids() {
    use super::registry::Destination;
    let requested = Destination::parse("demo").unwrap();
    assert!(Destination::parse("docker.io/library/demo:latest").unwrap() == requested);
    assert!(Destination::parse("demo:old").unwrap() != requested);
    assert!(Destination::parse("registry.example:5000/demo:latest").unwrap() != requested);
}
