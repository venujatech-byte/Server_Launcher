//! Regression coverage for usage parsing and bounded build-cache cleanup.

use super::{
    backend::{cache_filter, count, prune_args, Usage},
    usage::share,
};

#[test]
fn cleanup_has_a_bounded_age_and_only_targets_build_cache() {
    assert_eq!(cache_filter(7).as_deref(), Some("until=168h"));
    assert!(cache_filter(0).is_none());
    assert!(cache_filter(366).is_none());
    assert_eq!(
        prune_args("until=168h"),
        [
            "prune",
            "--builder",
            "default",
            "--filter",
            "until=168h",
            "--force"
        ]
    );
}

#[test]
fn disk_usage_accepts_docker_counts_and_sizes() {
    assert_eq!(count(&serde_json::json!("4")), "4");
    assert_eq!(count(&serde_json::json!(0)), "0");
    let usage = |size, reclaimable| {
        serde_json::from_value::<Usage>(serde_json::json!({
            "Type": "Images", "TotalCount": "4", "Active": 0,
            "Size": size, "Reclaimable": reclaimable
        })).unwrap()
    };
    let row = usage("90.11kB", "43.1MB (20%)");
    assert_eq!(row.size.value, Some(90_110));
    assert_eq!(row.reclaimable.value, Some(43_100_000));
    assert_eq!(row.reclaimable.raw, "43.1MB (20%)");
    assert_eq!(usage("unknown", "0B").size.value, None);
    assert_eq!(share(0, 0), 0.0);
    assert_eq!(share(1, 4), 0.25);
    assert_eq!(share(2, 1), 1.0);
}

#[test]
fn closing_disk_usage_discards_the_pending_report() {
    use super::{Maintenance, Read};
    let (send, receiver) = std::sync::mpsc::channel();
    let mut maintenance = Maintenance {
        open: true,
        pending: Some(Read::from_receiver(receiver)),
        ..Default::default()
    };
    maintenance.close();
    assert!(!maintenance.open);
    assert!(send.send(Err("fixture".into())).is_err());
}
