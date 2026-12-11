//! Reads disk usage and submits a scoped build-cache cleanup to the queue.

use crate::docker::{jobs::{Job, JobEngine, JobOutput, JobQueue}, parsers::{json_rows, parse_bytes_value}, Engine, FormattedValue};
use serde::Deserialize;
use serde_json::Value;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Usage {
    #[serde(rename = "Type")]
    pub(super) kind: String,
    pub(super) total_count: Value,
    pub(super) active: Value,
    #[serde(deserialize_with = "usage_bytes")]
    pub(super) size: FormattedValue<u64>,
    #[serde(deserialize_with = "usage_bytes")]
    pub(super) reclaimable: FormattedValue<u64>,
}

fn usage_bytes<'de, D: serde::Deserializer<'de>>(input: D) -> Result<FormattedValue<u64>, D::Error> {
    let raw = String::deserialize(input)?;
    let amount = raw.split_once(" (").map_or(raw.as_str(), |(amount, _)| amount);
    let value = parse_bytes_value(amount);
    Ok(FormattedValue { raw, value })
}

pub(super) struct Report {
    pub(super) rows: Vec<Usage>,
    pub(super) prune_support: Result<(), String>,
}

pub(super) fn report(engine: Engine, cancel: &AtomicBool) -> Result<Report, String> {
    let output = engine.read_with_cancel("system", &["df", "--format", "{{json .}}"], Some(cancel))?;
    let rows = json_rows::<Usage>(&output)
        .map(|row| row.map_err(|_| "Docker returned unreadable disk usage.".to_owned()))
        .collect::<Result<Vec<_>, _>>()?;
    if rows.is_empty() {
        return Err("Docker returned no disk usage rows.".into());
    }
    let prune_support = require_filtered_prune(&engine, Some(cancel));
    Ok(Report { rows, prune_support })
}

fn require_filtered_prune(engine: &Engine, cancel: Option<&AtomicBool>) -> Result<(), String> {
    let help = engine
        .read_with_cancel("buildx", &["prune", "--help"], cancel)
        .map_err(|_| "Build cache cleanup requires Docker Buildx on this machine.".to_owned())?;
    if !help.contains("--filter") {
        return Err("Update Docker Buildx to use filtered cache cleanup on this machine.".into());
    }
    Ok(())
}

pub(super) fn count(value: &Value) -> String {
    value
        .as_u64()
        .or_else(|| value.as_str()?.parse().ok())
        .map_or("Unavailable".into(), |value| value.to_string())
}

pub(super) fn cache_filter(days: u16) -> Option<String> {
    (1..=365)
        .contains(&days)
        .then(|| format!("until={}h", u32::from(days) * 24))
}

pub(super) fn prune_args(filter: &str) -> [&str; 6] {
    [
        "prune",
        "--builder",
        "default",
        "--filter",
        filter,
        "--force",
    ]
}

pub(super) fn submit(queue: &mut JobQueue, engine: &Engine, days: u16) -> Result<Job, String> {
    let filter = cache_filter(days).ok_or("Choose a cache age from 1 to 365 days.")?;
    let target = engine.clone();
    let check = Box::new(move || require_filtered_prune(&target, None));
    queue
        .submit_checked(
            match engine {
                Engine::Local(target) => JobEngine::Local(target),
                Engine::Remote(engine) => JobEngine::Ssh(engine),
            },
            "buildx",
            &prune_args(&filter),
            Duration::from_secs(300),
            JobOutput::Redact(Vec::new()),
            Some(check),
        )
        .map_err(|error| error.to_string())
}
