//! Own the temporary Compose config and wipe its strings before releasing it.

use serde_json::Value;
use zeroize::Zeroize;

pub(super) struct ConfigModel(pub(super) Value);

impl ConfigModel {
    pub(super) fn parse(input: &str, failure: &str) -> Result<Self, String> {
        let model = Self(serde_json::from_str(input).map_err(|_| failure)?);
        // Reject incomplete reviews before missing sections can look like empty scope.
        let services = model.0["services"].as_object().ok_or(failure)?;
        if !services.values().all(Value::is_object) {
            return Err(failure.into());
        }
        for field in ["networks", "volumes"] {
            let Some(section) = model.0.get(field) else { continue };
            for definition in section.as_object().ok_or(failure)?.values() {
                if !definition.is_object()
                    || definition.get("external").is_some_and(|v| !v.is_boolean())
                    || definition.get("name").is_some_and(|v| !v.is_string())
                {
                    return Err(failure.into());
                }
            }
        }
        Ok(model)
    }
}

impl Drop for ConfigModel {
    fn drop(&mut self) {
        scrub(&mut self.0);
    }
}

fn scrub(value: &mut Value) {
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(items) => items.iter_mut().for_each(scrub),
        Value::Object(entries) => {
            for (mut key, mut item) in std::mem::take(entries) {
                key.zeroize();
                scrub(&mut item);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
#[test]
fn config_cleanup_visits_nested_values_and_removes_object_keys() {
    let mut model = serde_json::json!(["credential", ["nested"], {"credential-key": "value"}]);
    scrub(&mut model);
    assert_eq!(model, serde_json::json!(["", [""], {}]));
}

#[cfg(test)]
#[test]
fn compose_review_rejects_malformed_scope_without_echoing_values() {
    let parse = |input| ConfigModel::parse(input, "invalid config");
    assert!(parse(r#"{"services":{"app":{}}}"#).is_ok());
    assert!(parse(r#"{"services":{},"networks":{"edge":{"external":true}}}"#).is_ok());
    for invalid in [
        "null",
        r#"{"services":[]}"#,
        r#"{"services":{"app":null}}"#,
        r#"{"services":{},"volumes":[]}"#,
        r#"{"services":{},"networks":{"edge":{"external":"private-value"}}}"#,
        r#"{"services":{},"volumes":{"db":{"name":42}}}"#,
    ] {
        assert_eq!(parse(invalid).err().as_deref(), Some("invalid config"));
    }
}
