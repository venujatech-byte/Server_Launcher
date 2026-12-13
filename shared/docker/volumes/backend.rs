//! Read Docker resource details and reconcile container attachments.

use super::*;
use std::sync::atomic::AtomicBool;
use crate::docker::parsers::{json_rows, resource_ids, verified_rows};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Volume {
    pub(super) name: String,
    pub(super) driver: String,
}

#[derive(Clone, Deserialize, Eq, PartialEq)]
pub(super) struct Details {
    pub(super) name: String,
    pub(super) driver: String,
    pub(super) scope: Option<String>,
    pub(super) created: Option<String>,
    pub(super) mountpoint: Option<String>,
    pub(super) compose: Option<String>,
    pub(super) size: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Mount {
    #[serde(rename = "Type")]
    kind: String,
    name: Option<String>,
    destination: String,
    #[serde(rename = "RW")]
    writable: bool,
}

#[derive(Deserialize)]
pub(super) struct Container {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) state: String,
    // Explicit null means empty. A missing field cannot prove non-use.
    #[serde(deserialize_with = "Option::deserialize")]
    mounts: Option<Vec<Mount>>,
}

#[derive(Clone)]
pub(super) struct Attachment {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) state: String,
    pub(super) destination: String,
    pub(super) writable: bool,
}

pub(super) type AttachmentIndex = HashMap<String, Vec<Attachment>>;

pub(super) struct Inventory {
    pub(super) rows: Vec<Volume>,
    pub(super) attachments: Result<AttachmentIndex, String>,
}

impl Inventory {
    pub(super) fn attachments_for(&self, name: &str) -> Option<&[Attachment]> {
        self.attachments.as_ref().ok().map(|index| index.get(name).map_or(&[][..], Vec::as_slice))
    }
}

pub(super) struct Inspection {
    pub(super) volume: Details,
    pub(super) attachments: Vec<Attachment>,
}

// Keep the host source path and driver options out of attachment snapshots.
const MOUNT_FORMAT: &str = concat!(
    r#"{"id":{{json .Id}},"name":{{json .Name}},"state":{{json .State.Status}},"mounts":["#,
    r#"{{range $i, $mount := .Mounts}}{{if $i}},{{end}}"#,
    r#"{"Type":{{json .Type}},{{if eq .Type "volume"}}"Name":{{json .Name}},{{end}}"#,
    r#""Destination":{{json .Destination}},"RW":{{json .RW}}}{{end}}]}"#,
);
const LIST_FORMAT: &str = r#"{"Name":{{json .Name}},"Driver":{{json .Driver}}}"#;
const LIST_FLAGS: &[&str] = &["ls", "--format", LIST_FORMAT];

pub(super) fn read_inventory(engine: Engine, cancel: &AtomicBool) -> Result<Inventory, String> {
    let list = crate::docker::DockerCommand::new(engine.target(), "volume").args(LIST_FLAGS.iter().copied());
    if let Some(output) = crate::docker::inventory::remote_snapshot(&engine, list, None, MOUNT_FORMAT, cancel)? {
        let snapshot = crate::docker::inventory::split_snapshot(&output)?;
        let rows = volume_rows(snapshot.rows)?;
        let attachments = match snapshot.attachments {
            Some((ids, inspected)) if !rows.is_empty() => (|| {
                let ids = resource_ids(ids)?;
                let mut index = HashMap::new();
                verified_attachments(inspected, &ids, &mut index)?;
                Ok(index)
            })(),
            _ if rows.is_empty() => Ok(HashMap::new()),
            _ => Err("Could not inspect volume attachments on the selected engine. Refresh to retry.".into()),
        };
        return Ok(Inventory { rows, attachments });
    }
    let rows = volume_rows(&engine.read("volume", LIST_FLAGS, cancel)?)?;
    let attachments = if rows.is_empty() {
        Ok(HashMap::new())
    } else {
        read_attachments(&engine, None, cancel)
    };
    Ok(Inventory { rows, attachments })
}

fn volume_rows(output: &str) -> Result<Vec<Volume>, String> {
    json_rows(output).map(|row| row.map_err(|_| "Docker returned an unreadable volume.".into()))
        .collect()
}

fn read_attachments(engine: &Engine, volume: Option<&str>, cancel: &AtomicBool) -> Result<AttachmentIndex, String> {
    let filter = volume.map(|name| format!("volume={name}"));
    let mut args = crate::docker::inventory::CONTAINER_IDS.to_vec();
    if let Some(filter) = &filter {
        args.extend(["--filter", filter]);
        if let Some(index) = crate::docker::inventory::remote_containers(
            engine, cancel, &args, MOUNT_FORMAT, |rows, ids| {
                let mut index = HashMap::new();
                verified_attachments(rows, ids, &mut index)?;
                Ok(index)
            },
        )? {
            return Ok(index);
        }
    }
    let output = engine.read("ps", &args, cancel)
        .map_err(|error| format!("Could not verify volume attachments: {error}"))?;
    let ids = resource_ids(&output)
        .map_err(|error| format!("Could not verify volume attachments: {error}"))?;
    let mut index = HashMap::new();
    for result in engine.inspect_batches("container", &ids, 64, MOUNT_FORMAT, cancel) {
        let (batch, output) = result
            .map_err(|error| format!("Could not inspect volume attachments: {error}"))?;
        verified_attachments(&output, batch, &mut index)?;
    }
    Ok(index)
}

pub(super) fn verified_attachments(
    output: &str, ids: &[impl AsRef<str>], index: &mut AttachmentIndex,
) -> Result<(), String> {
    let rows = json_rows::<Container>(output)
        .map(|row| row.map_err(|_| "Docker returned an unreadable mount list.".into()));
    for container in verified_rows(rows, ids, |row| &row.id,
        "Container inventory changed while checking volume attachments. Refresh and try again.")? {
        add_attachments(index, container)?;
    }
    Ok(())
}

pub(super) fn add_attachments(index: &mut AttachmentIndex, container: Container) -> Result<(), String> {
    for mount in container.mounts.into_iter().flatten() {
        if mount.kind != "volume" {
            continue;
        }
        let name = mount
            .name
            .filter(|name| valid_name(name))
            .ok_or("Docker returned a volume attachment without a valid name.")?;
        index.entry(name).or_default().push(Attachment {
            id: container.id.clone(),
            name: container.name.trim_start_matches('/').into(),
            state: container.state.clone(),
            destination: mount.destination,
            writable: mount.writable,
        });
    }
    Ok(())
}

pub(super) fn inspect_details(engine: &Engine, name: &str, cancel: &AtomicBool) -> Result<Details, String> {
    if !valid_name(name) {
        return Err("Enter a valid Docker volume name.".into());
    }
    let format = r#"{"name":{{json .Name}},"driver":{{json .Driver}},"scope":{{json .Scope}},"created":{{json .CreatedAt}},"mountpoint":{{json .Mountpoint}},"compose":{{if .Labels}}{{json (index .Labels "com.docker.compose.project")}}{{else}}null{{end}},"size":{{if .UsageData}}{{json .UsageData.Size}}{{else}}null{{end}}}"#;
    let output = engine.read("volume", &["inspect", "--format", format, "--", name], cancel)?;
    let details: Details = serde_json::from_str(&output)
        .map_err(|_| "Docker returned unreadable volume details.".to_owned())?;
    if details.name != name {
        return Err("Docker returned details for a different volume.".into());
    }
    Ok(details)
}

pub(super) fn inspect(engine: Engine, name: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    let volume = inspect_details(&engine, name, cancel)?;
    let attachments = read_attachments(&engine, Some(name), cancel)?
        .remove(name)
        .unwrap_or_default();
    Ok(Inspection {
        volume,
        attachments,
    })
}

pub(super) fn valid_name(name: &str) -> bool {
    (2..=255).contains(&name.len()) && crate::docker::parsers::valid_resource_name(name)
}

pub(super) fn attachment_names(attachments: &[Attachment]) -> String {
    let mut names = attachments
        .iter()
        .map(|entry| entry.name.as_str())
        .collect::<Vec<_>>();
    names.sort_unstable();
    names.dedup();
    names.join(", ")
}

pub(super) fn measure_size(
    engine: &Engine,
    name: &str,
    cancel: &AtomicBool,
) -> Result<FormattedValue<u64>, String> {
    let format = r#"{{range .Volumes}}[{{json .Name}},{{json .Size}}]{{println}}{{end}}"#;
    let output = engine.read(
        "system",
        &["df", "--verbose", "--format", format],
        cancel,
    )?;
    measured_size(&output, name)
}

fn measured_size(output: &str, name: &str) -> Result<FormattedValue<u64>, String> {
    let mut selected = None;
    for row in json_rows::<[String; 2]>(output) {
        let [volume, size] = row.map_err(|_| "Docker returned unreadable volume usage.")?;
        if volume == name {
            if selected.is_some() {
                return Err("Docker returned duplicate volume measurements.".into());
            }
            selected = Some(crate::docker::parse_formatted_bytes(size));
        }
    }
    selected
        .filter(|size| size.value.is_some())
        .ok_or_else(|| "Docker did not report a size for this volume.".to_owned())
}

#[cfg(test)]
#[test]
fn volume_size_matches_only_the_selected_volume() {
    let output = r#"["project_db_old","24MB"]
["project_db","0B"]
["other","N/A"]"#;
    let size = measured_size(output, "project_db").unwrap();
    assert_eq!(size.raw, "0B");
    assert_eq!(size.value, Some(0));
    assert!(measured_size(output, "project").is_err());
    assert!(measured_size(output, "other").is_err());
    assert!(measured_size(&format!("{output}\n{output}"), "project_db").is_err());
    assert!(measured_size("project_db\t0B", "project_db").is_err());
}
