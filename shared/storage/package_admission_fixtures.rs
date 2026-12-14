//! The production history projection through strict vault admission, with no
//! Apps state, manager discovery, or package execution.

use super::{admission::PACKAGE_HISTORY_CHANGE, prepare_credential_free_settings, PortableBackup};
use serde_json::{json, Value};

fn settings(history: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"servers":[],"ssh_hosts":[],"package_downloads":history})).unwrap()
}

fn rows(count: usize) -> Vec<Value> {
    (0..count)
        .rev()
        .map(|i| json!({"package":format!("test{i}"),"manager":"apt"}))
        .collect()
}

#[test]
fn accepted_local_and_remote_history_keep_order_duplicates_and_endpoint_caps() {
    let mut local = rows(49);
    local.push(local[0].clone());
    let source = settings(json!({
        "local": local,
        "remote-a": rows(50),
        "remote-b": [{"package":"other","manager":"dnf5"}],
    }));
    let exact = source.clone();
    let portable = prepare_credential_free_settings(&source).unwrap();
    let decoded = PortableBackup::from_bytes(&portable).unwrap();
    assert_eq!(
        serde_json::to_value(&decoded.config.package_downloads).unwrap(),
        serde_json::from_slice::<Value>(&source).unwrap()["package_downloads"],
    );
    assert_eq!(&source, &exact);
    let rebuilt = serde_json::to_vec(&decoded.config).unwrap();
    assert_eq!(
        prepare_credential_free_settings(&rebuilt).unwrap(),
        portable
    );
}

#[test]
fn authored_loss_is_declined_and_omitted_history_stays_omitted() {
    for source in [
        settings(json!({"local":[{"package":"test","manager":"unknown-manager"}]})),
        settings(json!({"remote-a":[{"package":"test","manager":"APT"}]})),
        settings(json!({"remote-a":[{"package":"invalid package","manager":"apt"}]})),
        settings(json!({"local":rows(51)})),
        settings(json!({"local":rows(1),"remote-a":rows(51)})),
        settings(json!({"remote-a":[],"local":rows(1)})),
        settings(json!({"local":[]})),
    ] {
        let exact = source.clone();
        assert_eq!(
            prepare_credential_free_settings(&source).unwrap_err(),
            PACKAGE_HISTORY_CHANGE
        );
        assert_eq!(source, exact);
    }

    let source = br#"{"servers":[],"ssh_hosts":[],"future":{"keep":"opaque"}}"#;
    let portable = prepare_credential_free_settings(source).unwrap();
    let config = &serde_json::from_slice::<Value>(&portable).unwrap()["config"];
    assert!(config.get("package_downloads").is_none());
    assert_eq!(config["future"]["keep"], "opaque");

    // The existing DTO drops an explicitly empty map before runtime projection.
    assert!(prepare_credential_free_settings(&settings(json!({}))).is_err());
}

#[test]
fn winget_history_is_admitted_only_where_the_real_loader_supports_it() {
    let source = settings(json!({"local":[{"package":"VideoLAN.VLC","manager":"winget"}]}));
    let result = prepare_credential_free_settings(&source);
    #[cfg(windows)]
    assert!(result.is_ok());
    #[cfg(not(windows))]
    assert_eq!(result.unwrap_err(), PACKAGE_HISTORY_CHANGE);
}
