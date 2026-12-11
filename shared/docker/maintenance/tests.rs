//! Regression coverage for usage parsing and bounded build-cache cleanup.

use super::{
    backend::{cache_filter, count, prune_args},
    usage::{bytes, share},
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
    assert_eq!(bytes("43.1MB (20%)"), Some(43_100_000));
    assert_eq!(bytes("90.11kB"), Some(90_110));
    assert_eq!(bytes("unknown"), None);
    assert_eq!(share(0, 0), 0.0);
    assert_eq!(share(1, 4), 0.25);
    assert_eq!(share(2, 1), 1.0);
}
