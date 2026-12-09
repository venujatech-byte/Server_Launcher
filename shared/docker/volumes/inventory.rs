//! Read Docker resource details and reconcile container attachments.

use super::*;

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

pub(super) struct Inspection {
    pub(super) volume: Details,
    pub(super) attachments: Vec<Attachment>,
}

pub(super) fn read_inventory(engine: Engine) -> Result<Inventory, String> {
    let output = engine.read("volume", &["ls", "--format", "{{json .}}"])?;
    let rows = parse_json_lines(&output)?
        .into_iter()
        .map(|json| {
            serde_json::from_value(json)
                .map_err(|_| "Docker returned an unreadable volume.".to_owned())
        })
        .collect::<Result<Vec<Volume>, String>>()?;
    let attachments = if rows.is_empty() {
        Ok(HashMap::new())
    } else {
        read_attachments(&engine, None)
    };
    Ok(Inventory { rows, attachments })
}

pub(super) fn read_attachments(engine: &Engine, volume: Option<&str>) -> Result<AttachmentIndex, String> {
    let filter = volume.map(|name| format!("volume={name}"));
    let mut args = vec!["--all", "--no-trunc", "--format", "{{json .ID}}"];
    if let Some(filter) = &filter {
        args.extend(["--filter", filter]);
    }
    let ids = parse_json_lines(
        &engine
            .read("ps", &args)
            .map_err(|error| format!("Could not verify volume attachments: {error}"))?,
    )?;
    let mut index = HashMap::new();
    for batch in ids.chunks(64) {
        let format = r#"{"id":{{json .Id}},"name":{{json .Name}},"state":{{json .State.Status}},"mounts":{{json .Mounts}}}"#;
        let mut args = vec!["inspect", "--format", format, "--"];
        for id in batch {
            args.push(
                id.as_str()
                    .filter(|id| super::super::valid_container_id(id))
                    .ok_or(
                    "Docker returned an invalid container ID while checking volume attachments.",
                )?,
            );
        }
        let output = engine
            .read("container", &args)
            .map_err(|error| format!("Could not inspect volume attachments: {error}"))?;
        let rows = parse_json_lines(&output)?;
        if rows.len() != batch.len() {
            return Err("Container inventory changed while checking volume attachments. Refresh and try again.".into());
        }
        let mut checked = std::collections::HashSet::new();
        for row in rows {
            let container: Container = serde_json::from_value(row)
                .map_err(|_| "Docker returned an unreadable mount list.".to_owned())?;
            if !super::super::valid_container_id(&container.id)
                || !batch
                    .iter()
                    .any(|id| id.as_str() == Some(container.id.as_str()))
                || !checked.insert(container.id.clone())
            {
                return Err(
                    "Docker returned an invalid container ID while inspecting attachments.".into(),
                );
            }
            add_attachments(&mut index, container)?;
        }
    }
    Ok(index)
}

pub(super) fn add_attachments(index: &mut AttachmentIndex, container: Container) -> Result<(), String> {
    for mount in container.mounts.into_iter().flatten() {
        if mount.kind != "volume" {
            continue;
        }
        let name = mount
            .name
            .filter(|name| !name.is_empty())
            .ok_or("Docker returned a volume attachment without a name.")?;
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

pub(super) fn inspect_details(engine: &Engine, name: &str) -> Result<Details, String> {
    if !valid_name(name) {
        return Err("Enter a valid Docker volume name.".into());
    }
    let format = r#"{"name":{{json .Name}},"driver":{{json .Driver}},"scope":{{json .Scope}},"created":{{json .CreatedAt}},"mountpoint":{{json .Mountpoint}},"compose":{{if .Labels}}{{json (index .Labels "com.docker.compose.project")}}{{else}}null{{end}},"size":{{if .UsageData}}{{json .UsageData.Size}}{{else}}null{{end}}}"#;
    let output = engine.read("volume", &["inspect", "--format", format, "--", name])?;
    let details: Details = serde_json::from_str(&output)
        .map_err(|_| "Docker returned unreadable volume details.".to_owned())?;
    if details.name != name {
        return Err("Docker returned details for a different volume.".into());
    }
    Ok(details)
}

pub(super) fn inspect(engine: Engine, name: &str) -> Result<Inspection, String> {
    let volume = inspect_details(&engine, name)?;
    let attachments = read_attachments(&engine, Some(name))?
        .remove(name)
        .unwrap_or_default();
    Ok(Inspection {
        volume,
        attachments,
    })
}

pub(super) fn valid_name(name: &str) -> bool {
    name.len() >= 2
        && name.len() <= 255
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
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
