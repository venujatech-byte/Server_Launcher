//! Reads image inventory, dependencies, inspection and history.

use crate::docker::{parse_json_lines, parsers::{json_rows, resource_ids, verified_rows}, DockerCommand, Engine, FormattedValue};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

#[derive(Deserialize, PartialEq)]
pub(super) struct Image {
    #[serde(rename = "ID")]
    pub(super) id: String,
    #[serde(rename = "Repository")]
    pub(super) repository: String,
    #[serde(rename = "Tag")]
    pub(super) tag: String,
    #[serde(rename = "Size", deserialize_with = "image_size")]
    pub(super) size: FormattedValue<u64>,
}

fn image_size<'de, D: serde::Deserializer<'de>>(input: D) -> Result<FormattedValue<u64>, D::Error> {
    String::deserialize(input).map(crate::docker::parse_formatted_bytes)
}

pub(super) struct Inventory {
    pub(super) images: Vec<Image>,
    pub(super) dependents: Option<HashMap<String, Vec<String>>>,
}

#[derive(Deserialize)]
pub(super) struct Use {
    id: String,
    pub(super) image: String,
    pub(super) name: String,
}

const LIST_FORMAT: &str = concat!(
    r#"{"ID":{{json .ID}},"Repository":{{json .Repository}},"#,
    r#""Tag":{{json .Tag}},"Size":{{json .Size}}}"#,
);
const LIST_FLAGS: &[&str] = &["--no-trunc", "--format", LIST_FORMAT];
const USE_FORMAT: &str = r#"{"id":{{json .Id}},"image":{{json .Image}},"name":{{json .Name}}}"#;

pub(super) fn inventory(engine: Engine, cancel: &AtomicBool) -> Result<Inventory, String> {
    let cancel = Some(cancel);
    let list = DockerCommand::new(engine.target(), "images").args(LIST_FLAGS.iter().copied());
    if let Some(output) = crate::docker::inventory::remote_snapshot(&engine, list, None, USE_FORMAT, cancel)? {
        let snapshot = crate::docker::inventory::split_snapshot(&output)?;
        let images = image_rows(snapshot.rows)?;
        let dependents = if images.is_empty() {
            Some(HashMap::new())
        } else {
            snapshot.attachments.and_then(|(ids, inspected)| {
                let requested = resource_ids(ids).ok()?;
                let mut result = HashMap::new();
                add_uses(&mut result, verified_uses(inspected, &requested).ok()?);
                Some(result)
            })
        };
        return Ok(Inventory { images, dependents });
    }
    let images = image_rows(&engine.read_with_cancel("images", LIST_FLAGS, cancel)?)?;
    let dependents = if images.is_empty() {
        Some(HashMap::new())
    } else {
        read_dependents(&engine, cancel).ok()
    };
    Ok(Inventory { images, dependents })
}

pub(super) fn image_rows(output: &str) -> Result<Vec<Image>, String> {
    json_rows::<Image>(output).map(|row| {
        let image = row?;
        validate_id(&image.id)?;
        Ok(image)
    }).collect()
}

fn add_uses(result: &mut HashMap<String, Vec<String>>, uses: Vec<Use>) {
    for row in uses {
        result.entry(row.image).or_default().push(row.name.trim_start_matches('/').into());
    }
}

pub(in crate::docker) fn dependents(engine: &Engine) -> Result<HashMap<String, Vec<String>>, String> {
    read_dependents(engine, None)
}

fn read_dependents(engine: &Engine, cancel: Option<&AtomicBool>) -> Result<HashMap<String, Vec<String>>, String> {
    let rows = engine.read_with_cancel("ps", &["--all", "--no-trunc", "--format", "{{json .ID}}"], cancel)?;
    let ids = resource_ids(&rows)?;
    let mut result: HashMap<String, Vec<String>> = HashMap::new();
    for read in engine.inspect_batches("container", &ids, 64, USE_FORMAT, cancel) {
        let (batch, lines) = read?;
        add_uses(&mut result, verified_uses(&lines, batch)?);
    }
    Ok(result)
}

pub(super) fn verified_uses(lines: &str, requested: &[impl AsRef<str>]) -> Result<Vec<Use>, String> {
    let rows = json_rows::<Use>(lines).map(|row| {
        let row = row.map_err(|_| "Docker returned unreadable image dependencies.")?;
        validate_id(&row.image)?;
        Ok(row)
    });
    verified_rows(rows, requested, |row| &row.id,
        "Container inventory changed while checking image dependencies. Refresh and try again.")
}

pub(in crate::docker) fn inspect_image(engine: &Engine, selector: &str) -> Result<Value, String> {
    engine.inspect("image", selector)
}

pub(super) fn matches_key(image: &Image, key: &(String, String, String)) -> bool {
    image.id == key.0 && image.repository == key.1 && image.tag == key.2
}

pub(in crate::docker) fn validate_id(id: &str) -> Result<(), String> {
    if id
        .strip_prefix("sha256:")
        .is_some_and(|hex| crate::docker::valid_container_id(hex) && !hex.bytes().any(|b| b.is_ascii_uppercase()))
    {
        Ok(())
    } else {
        Err("Docker returned an invalid image ID.".into())
    }
}

pub(super) fn history(engine: &Engine, id: &str, cancel: &AtomicBool) -> Result<Vec<Value>, String> {
    validate_id(id)?;
    const FORMAT: &str = r#"{"CreatedSince":{{json .CreatedSince}},"CreatedBy":{{json .CreatedBy}}}"#;
    history_rows(engine.read_with_cancel(
        "image",
        &["history", "--no-trunc", "--format", FORMAT, "--", id],
        Some(cancel),
    )?)
}

pub(super) fn history_rows(output: String) -> Result<Vec<Value>, String> {
    use zeroize::{Zeroize, Zeroizing};
    let output = Zeroizing::new(output);
    let mut rows = parse_json_lines(&output)?;
    for row in &mut rows {
        if let Some(Value::String(command)) = row.get_mut("CreatedBy") {
            // One Dockerfile instruction can span lines, including a credential on the next line.
            let mut lower = Zeroizing::new(command.to_ascii_lowercase());
            lower.retain(|ch| !ch.is_control());
            if crate::docker::jobs::sensitive(&lower) {
                command.zeroize();
                command.push_str("[redacted]");
            }
        }
    }
    Ok(rows)
}
