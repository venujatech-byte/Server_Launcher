//! Regression coverage for usage parsing and bounded build-cache cleanup.

use super::backend::{cache_filter, count, prune_args, readable_size};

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
fn disk_usage_accepts_docker_counts_and_preserves_valid_sizes() {
    assert_eq!(count(&serde_json::json!("4")), "4");
    assert_eq!(count(&serde_json::json!(0)), "0");
    assert_eq!(readable_size("43.1MB (20%)"), "43.1MB (20%)");
    assert_eq!(readable_size("unknown"), "Unavailable");
}
