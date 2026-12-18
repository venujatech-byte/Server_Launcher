//! Read-only preparation of a lossless subset of legacy launcher settings.
//! Callers must establish profile ownership and check generations separately.

use super::{runtime_settings::RuntimeSettings, BackupSecrets, ConfigFile, PortableBackup};
use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;
use zeroize::Zeroizing;

pub(super) const MAX_BYTES: usize = 64 * 1024 * 1024; // Existing vault payload limit.
const TOO_LARGE: &str = "Settings exceed the vault payload limit.";
pub(super) const INVALID: &str = "Expected complete, unambiguous launcher settings.";
pub(super) const SECRETS: &str = "Settings contain an inline password or an unsupported saved credential reference.";
pub(super) const LOSSY: &str = "Typed settings would drop or change an existing field.";
pub(super) const RUNTIME_CHANGE: &str =
    "An explicit theme or journal interval would change on the next settings save.";
pub(super) const PACKAGE_HISTORY_CHANGE: &str =
    "Package download history would change on the next settings save.";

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

// Restore fixtures model the DTO merge only; an omitted value is not an
// instruction to change the destination's settings.
#[cfg(test)]
pub(super) fn admit(source: &[u8]) -> Result<PortableBackup, String> {
    admit_with(source, false, |_, _| Ok(()))
}

pub(super) fn admit_for_runtime(source: &[u8]) -> Result<PortableBackup, String> {
    admit_runtime(source, false)
}

#[cfg(target_os = "linux")]
pub(super) fn admit_bound_for_runtime(source: &[u8]) -> Result<PortableBackup, String> {
    admit_runtime(source, true)
}

fn admit_runtime(source: &[u8], local_references: bool) -> Result<PortableBackup, String> {
    admit_with(source, local_references, |raw, config| {
        let (theme, journal_refresh_interval) = RuntimeSettings::load(config).saved_fields();
        if raw
            .get("theme")
            .is_some_and(|value| value.as_str() != theme.as_deref())
            || raw
                .get("journal_refresh_interval")
                .is_some_and(|value| value.as_u64() != journal_refresh_interval.map(u64::from))
        {
            return Err(RUNTIME_CHANGE.into());
        }
        // Materialize actual runtime defaults only where the source omitted
        // the field. The candidate must also be stable on the next save.
        config.theme = theme;
        config.journal_refresh_interval = journal_refresh_interval;
        let history =
            crate::apps::package_history::round_trip(std::mem::take(&mut config.package_downloads));
        if let Some(authored) = raw.get("package_downloads") {
            if &serde_json::to_value(&history).map_err(|_| INVALID)? != authored {
                return Err(PACKAGE_HISTORY_CHANGE.into());
            }
        }
        config.package_downloads = history;
        Ok(())
    })
}

/// First protection archives retain the exact historic server-list bytes.
/// Normalize that one legacy shape for review and archive recovery.
#[cfg(target_os = "linux")]
pub(super) fn admit_migration_source(source: &[u8]) -> Result<PortableBackup, String> {
    if source.len() > MAX_BYTES {
        return Err(TOO_LARGE.into());
    }
    if source.iter().copied().find(|byte| !byte.is_ascii_whitespace()) != Some(b'[') {
        return admit_bound_for_runtime(source);
    }
    let StrictJson(servers) = serde_json::from_slice(source).map_err(|_| INVALID)?;
    let canonical = canonical_json(&serde_json::json!({ "servers": servers }), b"")?;
    admit_bound_for_runtime(&canonical)
}

fn admit_with(
    source: &[u8],
    local_references: bool,
    project: impl FnOnce(&Value, &mut ConfigFile) -> Result<(), String>,
) -> Result<PortableBackup, String> {
    if source.len() > MAX_BYTES {
        return Err(TOO_LARGE.into());
    }
    let StrictJson(raw) = serde_json::from_slice(source).map_err(|_| INVALID)?;
    // Admit canonical settings objects, not alternate import formats that
    // generate keys, coerce types, or reinterpret arbitrary dictionaries.
    let hosts: &[Value] = match raw.get("ssh_hosts") {
        Some(hosts) => hosts.as_array().ok_or(INVALID)?,
        None => &[],
    };
    if !raw.get("servers").is_some_and(Value::is_array)
        || raw.get("backup_version").is_some()
        || raw.get("credentials").is_some()
    {
        return Err(INVALID.into());
    }
    // Check raw known auth fields before typed deserialization, which can
    // otherwise silently discard older inline desktop passwords.
    if hosts.iter().any(|host| {
        std::iter::once(host)
            .chain(["rdp", "vnc"].into_iter().filter_map(|name| host.get(name)))
            .any(|entry| entry.get("password").is_some()
                || (!local_references && entry.get("credential_ref").is_some()))
    }) {
        return Err(SECRETS.into());
    }
    // Deserialize directly from the already checked bytes instead of cloning
    // the complete JSON tree (opaque settings may contain large user values).
    let mut config: ConfigFile = serde_json::from_slice(source).map_err(|_| INVALID)?;

    let encoded = serde_json::to_value(&config).map_err(|_| INVALID)?;
    if !preserves_source(&raw, &encoded) {
        return Err(LOSSY.into());
    }

    project(&raw, &mut config)?;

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
    backup.validate_settings(local_references)?;
    if local_references {
        use base64::{engine::general_purpose::STANDARD, Engine};
        if backup.config.ssh_hosts.iter().flat_map(crate::remote_desktop::credentials::references)
            .any(|reference| reference.len() != 24 || STANDARD.decode_slice(reference, &mut [0; 16]) != Ok(16))
        {
            return Err(SECRETS.into());
        }
    }
    Ok(backup)
}

// Config includes HashMaps; a reviewed generation needs deterministic bytes.
pub(super) fn encode(backup: &PortableBackup) -> Result<Zeroizing<Vec<u8>>, String> {
    backup.validate()?;
    canonical_json(backup, b"")
}

pub(super) fn canonical_json(
    value: &impl serde::Serialize,
    prefix: &[u8],
) -> Result<Zeroizing<Vec<u8>>, String> {
    let mut canonical = serde_json::to_value(value).map_err(|_| INVALID)?;
    canonical.sort_all_objects();
    let mut bytes = Zeroizing::new(prefix.to_vec());
    serde_json::to_writer(&mut *bytes, &canonical).map_err(|_| INVALID)?;
    if bytes.len() > MAX_BYTES {
        return Err(TOO_LARGE.into());
    }
    Ok(bytes)
}
