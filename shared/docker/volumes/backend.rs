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

const MOUNT_FORMAT: &str = r#"{"id":{{json .Id}},"name":{{json .Name}},"state":{{json .State.Status}},"mounts":{{json .Mounts}}}"#;
const LIST_FORMAT: &str = r#"{"Name":{{json .Name}},"Driver":{{json .Driver}}}"#;
const LIST_FLAGS: &[&str] = &["ls", "--format", LIST_FORMAT];

pub(super) fn read_inventory(engine: Engine) -> Result<Inventory, String> {
    let list = crate::docker::DockerCommand::new(engine.target(), "volume").args(LIST_FLAGS.iter().copied());
    if let Some(snapshot) = crate::docker::inventory::remote_snapshot(&engine, list, None, MOUNT_FORMAT) {
        let snapshot = snapshot?;
        let rows = volume_rows(&snapshot.rows)?;
        let attachments = match snapshot.attachments {
            Some((ids, inspected)) if !rows.is_empty() => (|| {
                let ids = parse_json_lines(&ids)?;
                let ids = container_ids(&ids)?;
                let mut index = HashMap::new();
                verified_attachments(&inspected, &ids, &mut index)?;
                Ok(index)
            })(),
            _ if rows.is_empty() => Ok(HashMap::new()),
            _ => Err("Could not inspect volume attachments on the selected engine. Refresh to retry.".into()),
        };
        return Ok(Inventory { rows, attachments });
    }
    let rows = volume_rows(&engine.read("volume", LIST_FLAGS)?)?;
    let attachments = if rows.is_empty() {
        Ok(HashMap::new())
    } else {
        read_attachments(&engine, None)
    };
    Ok(Inventory { rows, attachments })
}

fn volume_rows(output: &str) -> Result<Vec<Volume>, String> {
    output.lines().filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).map_err(|_| "Docker returned an unreadable volume.".into()))
        .collect()
}

fn container_ids(rows: &[serde_json::Value]) -> Result<Vec<&str>, String> {
    rows.iter().map(|id| id.as_str()
        .filter(|id| crate::docker::valid_container_id(id))
        .ok_or_else(|| "Docker returned an invalid container ID while checking volume attachments.".to_owned()))
        .collect()
}

pub(super) fn read_attachments(engine: &Engine, volume: Option<&str>) -> Result<AttachmentIndex, String> {
    let filter = volume.map(|name| format!("volume={name}"));
    let mut args = vec!["--all", "--no-trunc", "--format", "{{json .ID}}"];
    if let Some(filter) = &filter {
        args.extend(["--filter", filter]);
    }
    let ids = parse_json_lines(
        &engine.read("ps", &args).map_err(|error| format!("Could not verify volume attachments: {error}"))?,
    )?;
    let ids = container_ids(&ids)?;
    let mut index = HashMap::new();
    for batch in ids.chunks(64) {
        let mut args = vec!["inspect", "--format", MOUNT_FORMAT, "--"];
        args.extend_from_slice(batch);
        let output = engine.read("container", &args)
            .map_err(|error| format!("Could not inspect volume attachments: {error}"))?;
        verified_attachments(&output, batch, &mut index)?;
    }
    Ok(index)
}

pub(super) fn verified_attachments(
    output: &str, ids: &[&str], index: &mut AttachmentIndex,
) -> Result<(), String> {
    let mut expected = ids.iter().copied().collect::<std::collections::HashSet<_>>();
    let invalid = "Container inventory changed while checking volume attachments. Refresh and try again.";
    if expected.len() != ids.len() {
        return Err(invalid.into());
    }
    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        let container: Container = serde_json::from_str(line)
            .map_err(|_| "Docker returned an unreadable mount list.".to_owned())?;
        if !expected.remove(container.id.as_str()) {
            return Err(invalid.into());
        }
        add_attachments(index, container)?;
    }
    if !expected.is_empty() {
        return Err(invalid.into());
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
