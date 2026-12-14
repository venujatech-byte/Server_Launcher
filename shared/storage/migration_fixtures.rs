//! A synthetic admission and encrypted round-trip proof only. There is no
//! activation, profile discovery, secret-provider lookup, or live writer here.

use super::{BackupSecrets, ConfigFile, PortableBackup};
use launcher_core::vault::Vault;
use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;
use zeroize::Zeroizing;

const INVALID: &str = "Expected complete, unambiguous launcher settings.";
const SECRETS: &str = "Settings with saved credentials need a separate migration.";
const LOSSY: &str = "Typed settings would drop or change an existing field.";

// Unlike deserializing directly into Value, reject duplicates in every object
// before a typed decoder or an opaque extension map can discard either value.
pub(super) struct StrictJson(pub(super) Value);

impl<'de> Deserialize<'de> for StrictJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct JsonVisitor;
        impl<'de> Visitor<'de> for JsonVisitor {
            type Value = Value;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("JSON with unique fields and integral numbers")
            }
            fn visit_bool<E: Error>(self, value: bool) -> Result<Value, E> {
                Ok(value.into())
            }
            fn visit_i64<E: Error>(self, value: i64) -> Result<Value, E> {
                Ok(value.into())
            }
            fn visit_u64<E: Error>(self, value: u64) -> Result<Value, E> {
                Ok(value.into())
            }
            fn visit_str<E: Error>(self, value: &str) -> Result<Value, E> {
                Ok(value.into())
            }
            fn visit_unit<E: Error>(self) -> Result<Value, E> {
                Ok(Value::Null)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Value, A::Error> {
                let mut values = Vec::new();
                while let Some(StrictJson(value)) = sequence.next_element()? {
                    values.push(value);
                }
                Ok(Value::Array(values))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
                let mut values = Map::new();
                while let Some((key, StrictJson(value))) = map.next_entry()? {
                    if values.insert(key, value).is_some() {
                        return Err(A::Error::custom(INVALID));
                    }
                }
                Ok(Value::Object(values))
            }
        }

        // Fractional/exponent syntax and integers outside u64/i64 would be
        // converted through f64. Decline them rather than guessing precision.
        deserializer.deserialize_any(JsonVisitor).map(Self)
    }
}

pub(super) fn preserves_source(source: &Value, round_trip: &Value) -> bool {
    match (source, round_trip) {
        (Value::Object(original), Value::Object(decoded)) => original.iter().all(|(key, value)| {
            decoded
                .get(key)
                .is_some_and(|next| preserves_source(value, next))
        }),
        (Value::Array(original), Value::Array(decoded)) => {
            original.len() == decoded.len()
                && original
                    .iter()
                    .zip(decoded)
                    .all(|(left, right)| preserves_source(left, right))
        }
        _ => source == round_trip,
    }
}

pub(super) fn admit(source: &[u8]) -> Result<PortableBackup, String> {
    let StrictJson(raw) = serde_json::from_slice(source).map_err(|_| INVALID)?;
    // This proof covers complete ConfigFile objects, not the legacy import
    // formats that fill in generated keys or flatten arbitrary dictionaries.
    if !["servers", "ssh_hosts"]
        .into_iter()
        .all(|key| raw.get(key).is_some_and(Value::is_array))
        || raw.get("backup_version").is_some()
        || raw.get("credentials").is_some()
    {
        return Err(INVALID.into());
    }

    let config: ConfigFile = serde_json::from_value(raw.clone()).map_err(|_| INVALID)?;
    if config.ssh_hosts.iter().any(|host| {
        !host.password.is_empty()
            || crate::remote_desktop::credentials::references(host)
                .next()
                .is_some()
    }) {
        return Err(SECRETS.into());
    }

    let encoded = serde_json::to_value(&config).map_err(|_| INVALID)?;
    if !preserves_source(&raw, &encoded) {
        return Err(LOSSY.into());
    }

    // Do not call PortableBackup::capture: it can look up saved credentials.
    let credentials = config
        .ssh_hosts
        .iter()
        .map(|host| {
            (
                host.id.clone(),
                BackupSecrets {
                    ssh: String::new(),
                    rdp: String::new(),
                    vnc: String::new(),
                },
            )
        })
        .collect();
    let backup = PortableBackup {
        backup_version: 1,
        config,
        credentials,
    };
    backup.validate()?;
    Ok(backup)
}

const COMPLETE: &[u8] = br#"{
    "servers":[{"key":"svc","name":"fixture","command":"unused","env":{"A":"fixture"},
        "headers":{"Accept":"application/json"},"future_server":{"items":[1,null,"x"]}}],
    "ssh_hosts":[{"id":"host","name":"fixture","host":"host.example.invalid","key_path":"/synthetic/no-key",
        "use_agent":false,"strict_host_key":true,"rdp":{"enabled":true},"vnc":{"enabled":false}}],
    "scripts":[{"id":"script","name":"fixture","script":"unused","host_id":"host"}],
    "ssh_idle":{"minutes":17},
    "remote_desktop":{"future_viewer":{"flag":true}},
    "theme":"dark","future_launcher":{"revisions":[1,2]}
}"#;

#[test]
fn reviewed_credential_free_settings_round_trip_without_touching_legacy() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("fixture.json");
    let archive = dir.path().join("original.slarchive");
    let copy = dir.path().join("reviewed.slbackup");
    std::fs::write(&source, COMPLETE).unwrap();

    // The legacy archive preserves even formatting; the portable settings copy
    // preserves all supplied values and fills only missing typed defaults.
    let passphrase = "disposable migration fixture";
    Vault::archive_legacy(&source, &archive, passphrase, |bytes| {
        admit(bytes).map(|_| ())
    })
    .unwrap();
    let original = Vault::open(&archive)
        .unwrap()
        .unlock(passphrase)
        .unwrap()
        .read()
        .unwrap();
    assert_eq!(original.as_slice(), COMPLETE);

    let backup = admit(COMPLETE).unwrap();
    let portable = Zeroizing::new(serde_json::to_vec(&backup).unwrap());
    Vault::create(&copy, passphrase, &portable).unwrap();
    let decrypted = Vault::open(&copy)
        .unwrap()
        .unlock(passphrase)
        .unwrap()
        .read()
        .unwrap();
    assert_eq!(decrypted.as_slice(), portable.as_slice());
    let restored = PortableBackup::from_bytes(&decrypted).unwrap();
    let restored_config = serde_json::to_value(&restored.config).unwrap();
    assert!(preserves_source(
        &serde_json::from_slice(COMPLETE).unwrap(),
        &restored_config
    ));
    assert_eq!(
        restored_config,
        serde_json::to_value(&backup.config).unwrap()
    );
    assert_eq!(restored.credentials.len(), 1);
    let secrets = &restored.credentials["host"];
    assert!(secrets.ssh.is_empty() && secrets.rdp.is_empty() && secrets.vnc.is_empty());
    assert_eq!(std::fs::read(&source).unwrap(), COMPLETE);
    assert!(!dir.path().join(".launcher-vault").exists());
}

#[test]
fn ambiguous_or_lossy_settings_leave_no_archive_and_keep_the_exact_source() {
    let cases = [
        (r#"{"servers":[]}"#, INVALID),
        (r#"{"servers":[],"ssh_hosts":[],"servers":[]}"#, INVALID),
        (
            r#"{"servers":[],"ssh_hosts":[],"future":{"same":1,"\u0073ame":2}}"#,
            INVALID,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[],"future":9007199254740992.123}"#,
            INVALID,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[],"future":18446744073709551616}"#,
            INVALID,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[],"ssh_idle":{"future_mode":"never-drop"}}"#,
            LOSSY,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[],"logs":{"future":[1]}}"#,
            LOSSY,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[],"scripts":[{"id":"s","name":"n","script":"unused","future":false}]}"#,
            LOSSY,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[{"id":"a","name":"a","host":"h","rdp":{"drives":[{"path":"/fixture","future":1}]}}]}"#,
            LOSSY,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[{"id":"a","name":"a","host":"h","rdp":{"password":"fixture-only"}}]}"#,
            LOSSY,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[{"id":"a","name":"a","host":"h","password":"fixture-only"}]}"#,
            SECRETS,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[{"id":"a","name":"a","host":"h","credential_ref":"fixture-only"}]}"#,
            SECRETS,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[{"id":"a","name":"a","host":"h","rdp":{"credential_ref":"fixture-only"}}]}"#,
            SECRETS,
        ),
        (
            r#"{"servers":[],"ssh_hosts":[{"id":"a","name":"a","host":"h","vnc":{"credential_ref":"fixture-only"}}]}"#,
            SECRETS,
        ),
    ];
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("fixture.json");
    let archive = dir.path().join("refused.slarchive");
    for (raw, reason) in cases {
        std::fs::write(&source, raw).unwrap();
        let error = Vault::archive_legacy(&source, &archive, "not used", |bytes| {
            admit(bytes).map(|_| ())
        })
        .unwrap_err();
        assert_eq!(error, reason);
        assert_eq!(std::fs::read(&source).unwrap(), raw.as_bytes());
        assert!(!archive.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
