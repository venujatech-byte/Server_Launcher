//! Own the temporary Compose config and wipe its strings before releasing it.

use serde_json::Value;
use zeroize::Zeroize;

pub(super) struct ConfigModel(pub(super) Value);

impl ConfigModel {
    pub(super) fn parse(input: &str, failure: &str) -> Result<Self, String> {
        serde_json::from_str(input).map(Self).map_err(|_| failure.into())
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
