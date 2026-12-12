//! Submits approved image actions and rechecks removal against the engine.

use crate::docker::{
    images::{dependents, inspect_image, validate_id},
    jobs::{Job, JobEngine, JobOutput, JobQueue, Preflight},
    Engine,
};
use super::dialog_actions::Action;
use std::time::Duration;

pub(super) fn submit(
    engine: &Engine,
    queue: &mut JobQueue,
    action: &Action,
    input: &str,
    secret: zeroize::Zeroizing<String>,
) -> Result<Job, String> {
    let mut check: Option<Preflight> = None;
    let args = match action {
        Action::Push { id, destination } => {
            let destination = crate::docker::registry::Destination::parse(destination)
                .ok_or("Invalid registry destination.")?;
            return crate::docker::registry::push(engine, queue, id, &destination);
        }
        Action::Login { destination } => {
            let destination = crate::docker::registry::Destination::parse(destination)
                .ok_or("Invalid registry destination.")?;
            return crate::docker::registry::login(engine, queue, &destination, input, secret);
        }
        Action::Import { path } => {
            return crate::docker::archives::Archive::Import {
                engine: engine.clone(),
                path: path.clone(),
            }
            .enqueue(queue);
        }
        Action::Export {
            path,
            id,
            reference,
        } => {
            return crate::docker::archives::Archive::Export {
                engine: engine.clone(),
                path: path.clone(),
                id: id.clone(),
                reference: reference.clone(),
            }
            .enqueue(queue);
        }
        Action::Pull if valid_reference(input) => vec!["pull", "--", input],
        Action::Tag { id, .. } if valid_reference(input) && !input.contains('@') => {
            vec!["tag", "--", id, input]
        }
        Action::Remove {
            id,
            reference,
            tag_only,
        } => {
            let engine = engine.clone();
            let selected_id = id.clone();
            let selected_reference = reference.clone();
            let tag_only = *tag_only;
            check = Some(Box::new(move || {
                verify_removal(
                    &engine,
                    &selected_id,
                    selected_reference.as_deref(),
                    tag_only,
                )
            }));
            vec![
                "rm",
                "--no-prune",
                "--",
                if tag_only {
                    reference.as_deref().ok_or("Select a tag to remove.")?
                } else {
                    id
                },
            ]
        }
        _ => return Err("Enter a valid image reference.".into()),
    };
    queue
        .submit_checked(
            match engine {
                Engine::Local(target) => JobEngine::Local(target),
                Engine::Remote(engine) => JobEngine::Ssh(engine),
            },
            "image",
            &args,
            Duration::from_secs(300),
            JobOutput::Redact(Vec::new()),
            check,
        )
        .map_err(|error| error.to_string())
}

fn verify_removal(
    engine: &Engine,
    id: &str,
    reference: Option<&str>,
    tag_only: bool,
) -> Result<(), String> {
    validate_id(id)?;
    if !tag_only {
        let uses = dependents(engine)
            .map_err(|_| "Could not verify the image’s container dependencies.".to_owned())?;
        if let Some(names) = uses.get(id) {
            return Err(format!("Image is in use by {}.", names.join(", ")));
        }
    }
    let selector = if tag_only {
        reference.ok_or("Select a tag to remove.")?
    } else {
        id
    };
    let image = inspect_image(engine, selector)?;
    if image["Id"].as_str() != Some(id) {
        return Err("The tag changed. Refresh and review the image again.".into());
    }
    let tags = image_tags(&image).ok_or("Could not verify the image’s tags.")?;
    let matches_review = if tag_only {
        tags.len() > 1 && tags.iter().any(|tag| tag.as_str() == reference)
    } else {
        match reference {
            Some(reference) => tags.len() == 1 && tags[0].as_str() == Some(reference),
            None => tags.is_empty(),
        }
    };
    if !matches_review {
        return Err("The image’s tags changed. Refresh and review it again.".into());
    }
    // shortcut: Docker CLI cannot lock a tag across inspect and rm, use a conditional engine operation if one becomes available.
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) struct TagReview {
    pub(super) tag_only: bool,
    pub(super) selectable: bool,
}

impl TagReview {
    pub(super) fn new(image: &serde_json::Value, repo: &str, tag: &str) -> Option<Self> {
        let tags = image_tags(image)?;
        let reference = format!("{repo}:{tag}");
        Some(Self {
            tag_only: tags.len() > 1,
            selectable: tags.is_empty() || tags.iter().any(|tag| tag == &reference),
        })
    }
}

fn image_tags(image: &serde_json::Value) -> Option<&[serde_json::Value]> {
    match image.get("RepoTags")? {
        serde_json::Value::Null => Some(&[]),
        serde_json::Value::Array(tags) => {
            // Only distinct tags can prove that removing one leaves another.
            let mut seen = std::collections::HashSet::new();
            for tag in tags {
                let tag = tag.as_str()?;
                if !valid_reference(tag) || (tags.len() > 1 && !seen.insert(tag)) {
                    return None;
                }
            }
            Some(tags)
        }
        _ => None,
    }
}

pub(in crate::docker) fn valid_reference(input: &str) -> bool {
    input.len() <= 512
        && input
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && input
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-_/+@[]:".contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_review_checks_the_selected_reference() {
        let image = serde_json::json!({"RepoTags":["app:v1", "app:v2"]});
        let review = TagReview::new(&image, "app", "v1").unwrap();
        assert!(review.selectable && review.tag_only);
        assert!(!TagReview::new(&image, "other", "v1").unwrap().selectable);
    }

    #[test]
    fn repeated_tags_cannot_authorize_tag_only_removal() {
        use serde_json::json;
        assert!(image_tags(&json!({"RepoTags":["app:v1", "app:v1"]})).is_none());
        assert!(image_tags(&json!({"RepoTags":["app:v1", null]})).is_none());
        assert_eq!(image_tags(&json!({"RepoTags":["app:v1", "app:v2"]})).unwrap().len(), 2);
        assert!(image_tags(&json!({"RepoTags":null})).unwrap().is_empty());
    }

    #[test]
    fn image_operands_cannot_be_cli_options_or_multiword() {
        assert!(valid_reference("registry.example:5000/team/app:v1"));
        assert!(!valid_reference("--force"));
        assert!(!valid_reference("app v1"));
    }
}
