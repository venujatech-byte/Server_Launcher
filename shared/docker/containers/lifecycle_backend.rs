//! Recheck reviewed container identity and queue lifecycle actions.

use crate::docker::{
    jobs::{Job, JobEngine, JobOutput, JobQueue},
    parse_inspect, Engine,
};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Start,
    Stop,
    Restart,
    Pause,
    Unpause,
    Rename,
    Remove,
}

impl Action {
    fn command(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Pause => "pause",
            Self::Unpause => "unpause",
            Self::Rename => "rename",
            Self::Remove => "rm",
        }
    }
}

pub(super) fn actions(state: &str) -> &'static [Action] {
    use Action::*;
    match state {
        "running" => &[Stop, Restart, Pause, Rename],
        "paused" => &[Unpause, Rename],
        "created" | "exited" => &[Start, Rename, Remove],
        "dead" => &[Remove],
        _ => &[],
    }
}

pub(super) fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

#[derive(Clone)]
pub(super) struct Review {
    pub(super) action: Action,
    pub(super) id: String,
    pub(super) name: String,
    pub(super) state: String,
    pub(super) rename_to: String,
    pub(super) dependencies: Vec<String>,
}

pub(super) fn submit(
    engine: &Engine,
    queue: &mut JobQueue,
    review: &Review,
) -> Result<Job, String> {
    let mut args = vec![review.action.command(), "--", review.id.as_str()];
    if review.action == Action::Rename {
        args.push(&review.rename_to);
    }
    let job_engine = match engine {
        Engine::Local(target) => JobEngine::Local(target),
        Engine::Remote(engine) => JobEngine::Ssh(engine),
    };
    let target = engine.clone();
    let expected = review.clone();
    let check = Box::new(move || {
        let inspect = target
            .read("container", &["inspect", "--", &expected.id])
            .and_then(|output| parse_inspect(&output))
            .map_err(|_| {
                "Could not verify the reviewed container. Refresh and try again.".to_owned()
            })?;
        let details = inspect
            .first()
            .ok_or("The reviewed container is no longer available.")?;
        verify_review(&expected, details)
    });
    queue
        .submit_checked(
            job_engine,
            "container",
            &args,
            Duration::from_secs(120),
            JobOutput::Hidden,
            Some(check),
        )
        .map_err(|error| error.to_string())
}

pub(super) fn verify_review(review: &Review, details: &Value) -> Result<(), String> {
    let name = details["Name"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches('/');
    let state = details["State"]["Status"].as_str().unwrap_or_default();
    if details["Id"].as_str() != Some(review.id.as_str())
        || name != review.name
        || state != review.state
        || !actions(state).contains(&review.action)
        || dependencies(details) != review.dependencies
    {
        return Err("The container or its attachments changed. Review the action again.".into());
    }
    Ok(())
}

pub(super) fn dependencies(details: &Value) -> Vec<String> {
    let mut result = Vec::new();
    if let Some(project) = details["Config"]["Labels"]["com.docker.compose.project"].as_str() {
        result.push(format!("Compose project: {project}"));
    }
    if let Some(networks) = details["NetworkSettings"]["Networks"].as_object() {
        if !networks.is_empty() {
            result.push(format!(
                "Networks: {}",
                networks.keys().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    if let Some(mounts) = details["Mounts"].as_array() {
        let volumes = mounts
            .iter()
            .filter_map(|mount| mount["Name"].as_str())
            .collect::<Vec<_>>();
        if !volumes.is_empty() {
            result.push(format!("Volumes: {}", volumes.join(", ")));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_actions_follow_inspected_state_and_names_cannot_be_options() {
        assert!(!actions("running").contains(&Action::Remove));
        assert!(actions("exited").contains(&Action::Remove));
        assert!(actions("paused").contains(&Action::Unpause));
        assert!(!valid_name("--force"));
        assert!(!valid_name("my container"));
        assert!(valid_name("my-container.1"));
    }

    #[test]
    fn queued_action_requires_the_confirmed_identity_state_and_dependencies() {
        let id = "a".repeat(64);
        let mut details = serde_json::json!({
            "Id": id,
            "Name": "/fixture",
            "State": { "Status": "exited" },
            "Mounts": [{ "Name": "fixture-data" }]
        });
        let review = Review {
            action: Action::Remove,
            id,
            name: "fixture".into(),
            state: "exited".into(),
            rename_to: String::new(),
            dependencies: dependencies(&details),
        };
        assert!(verify_review(&review, &details).is_ok());
        details["State"]["Status"] = "running".into();
        assert!(verify_review(&review, &details).is_err());
        details["State"]["Status"] = "exited".into();
        details["Mounts"] = serde_json::json!([]);
        assert!(verify_review(&review, &details).is_err());
        details["Mounts"] = serde_json::json!([{ "Name": "fixture-data" }]);
        details["Name"] = "/other".into();
        assert!(verify_review(&review, &details).is_err());
    }
}
