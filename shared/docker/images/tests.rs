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
    let record = |id: &str| serde_json::json!({"id": id, "image": "image-id", "name": "/app"}).to_string();
    let first = record("first");
    let second = record("second");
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
}
