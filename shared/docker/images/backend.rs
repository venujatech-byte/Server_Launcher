//! Reads image inventory, dependencies, inspection and history.

use crate::docker::{parse_inspect, parse_json_lines, DockerCommand, Engine};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
pub(super) struct Image {
    #[serde(rename = "ID")]
    pub(super) id: String,
    #[serde(rename = "Repository")]
    pub(super) repository: String,
    #[serde(rename = "Tag")]
    pub(super) tag: String,
    #[serde(rename = "Size")]
    pub(super) size: String,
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

pub(super) fn inventory(engine: Engine) -> Result<Inventory, String> {
    let list = DockerCommand::new(engine.target(), "images").args(LIST_FLAGS.iter().copied());
    if let Some(snapshot) = crate::docker::inventory::remote_snapshot(&engine, list, None, USE_FORMAT) {
        let snapshot = snapshot?;
        let images = image_rows(&snapshot.rows)?;
        let dependents = if images.is_empty() {
            Some(HashMap::new())
        } else {
            snapshot.attachments.and_then(|(ids, inspected)| {
                let requested = parse_json_lines(&ids).ok()?;
                let requested = container_ids(&requested).ok()?;
                let mut result = HashMap::new();
                add_uses(&mut result, verified_uses(&inspected, &requested).ok()?);
                Some(result)
            })
        };
        return Ok(Inventory { images, dependents });
    }
    let images = image_rows(&engine.read("images", LIST_FLAGS)?)?;
    let dependents = if images.is_empty() {
        Some(HashMap::new())
    } else {
        dependents(&engine).ok()
    };
    Ok(Inventory { images, dependents })
}

fn image_rows(output: &str) -> Result<Vec<Image>, String> {
    output.lines().filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).map_err(|error| error.to_string()))
        .collect()
}

fn container_ids(rows: &[Value]) -> Result<Vec<&str>, String> {
    rows.iter().map(|id| id.as_str()
        .filter(|id| crate::docker::valid_container_id(id))
        .ok_or_else(|| "Docker returned an invalid container ID.".to_owned()))
        .collect()
}

fn add_uses(result: &mut HashMap<String, Vec<String>>, uses: Vec<Use>) {
    for row in uses {
        result.entry(row.image).or_default().push(row.name.trim_start_matches('/').into());
    }
}

pub(in crate::docker) fn dependents(engine: &Engine) -> Result<HashMap<String, Vec<String>>, String> {
    let rows = engine.read("ps", &["--all", "--no-trunc", "--format", "{{json .ID}}"])?;
    let ids = parse_json_lines(&rows)?;
    let ids = container_ids(&ids)?;
    let mut result: HashMap<String, Vec<String>> = HashMap::new();
    for batch in ids.chunks(64) {
        let mut args = vec![
            "inspect",
            "--format",
            USE_FORMAT,
            "--",
        ];
        args.extend_from_slice(batch);
        let lines = engine.read("container", &args)?;
        add_uses(&mut result, verified_uses(&lines, batch)?);
    }
    Ok(result)
}

pub(super) fn verified_uses(lines: &str, requested: &[&str]) -> Result<Vec<Use>, String> {
    let changed = "Container inventory changed while checking image dependencies. Refresh and try again.";
    let mut expected = requested.iter().copied().collect::<HashSet<_>>();
    if expected.len() != requested.len() {
        return Err(changed.into());
    }
    let rows = lines.lines().filter(|line| !line.trim().is_empty())
        .map(serde_json::from_str::<Use>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Docker returned unreadable image dependencies.".to_owned())?;
    if !rows.iter().all(|row| expected.remove(row.id.as_str())) || !expected.is_empty() {
        return Err(changed.into());
    }
    Ok(rows)
}

pub(in crate::docker) fn inspect_image(engine: &Engine, selector: &str) -> Result<Value, String> {
    parse_inspect(&engine.read("image", &["inspect", "--", selector])?)?
        .into_iter()
        .next()
        .ok_or_else(|| "Docker returned no image details.".into())
}

pub(super) fn matches_key(image: &Image, key: &(String, String, String)) -> bool {
    image.id == key.0 && image.repository == key.1 && image.tag == key.2
}

pub(in crate::docker) fn validate_id(id: &str) -> Result<(), String> {
    if id
        .strip_prefix("sha256:")
        .is_some_and(crate::docker::valid_container_id)
    {
        Ok(())
    } else {
        Err("Docker returned an invalid image ID.".into())
    }
}

pub(super) fn history(engine: &Engine, id: &str) -> Result<Vec<Value>, String> {
    validate_id(id)?;
    parse_json_lines(&engine.read(
        "image",
        &["history", "--no-trunc", "--format", "{{json .}}", "--", id],
    )?)
}
