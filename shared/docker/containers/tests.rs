//! Regression coverage for container port and mount details.

use super::backend::{mount_description, public_summary};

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
        mount_description(&bind),
        "/srv/site → /app · bind, read-only"
    );
    let volume = serde_json::json!({"Type":"volume","Name":"site_data","Source":"/var/lib/docker/volumes/site_data/_data","Destination":"/data","RW":true});
    assert_eq!(
        mount_description(&volume),
        "site_data → /data · volume, read/write"
    );
}
