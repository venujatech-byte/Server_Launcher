//! Review image mutations and pass them to the engine job queue.

use crate::docker::{
    images::{dependents, inspect_image, validate_id},
    jobs::{Job, JobEngine, JobOutput, JobQueue, JobState, Preflight},
    page, Engine,
};
use egui::{RichText, Ui};
use std::time::Duration;

pub struct Selection<'a> {
    pub id: &'a str,
    pub repository: &'a str,
    pub tag: &'a str,
    pub inspect: Option<&'a serde_json::Value>,
    pub dependents: Option<&'a [String]>,
}

impl Selection<'_> {
    fn reference(&self) -> Option<String> {
        let reference = format!("{}:{}", self.repository, self.tag);
        if valid_reference(&reference) {
            Some(reference)
        } else {
            None
        }
    }
}

#[derive(Clone)]
enum Action {
    Pull,
    Import {
        path: std::path::PathBuf,
    },
    Export {
        path: std::path::PathBuf,
        id: String,
        reference: String,
    },
    Push {
        id: String,
        destination: String,
    },
    Login {
        destination: String,
    },
    Tag {
        id: String,
        source: String,
    },
    Remove {
        id: String,
        reference: Option<String>,
        tag_only: bool,
    },
}

impl Action {
    fn label(&self) -> &'static str {
        match self {
            Self::Pull => "Pull Image",
            Self::Import { .. } => "Import Image",
            Self::Export { .. } => "Export Image",
            Self::Push { .. } => "Push Image",
            Self::Login { .. } => "Registry Login",
            Self::Tag { .. } => "Tag Image",
            Self::Remove { tag_only: true, .. } => "Remove tag only",
            Self::Remove { .. } => "Remove Image",
        }
    }
}

struct Review {
    action: Action,
    input: String,
    secret: zeroize::Zeroizing<String>,
    error: Option<String>,
}

#[derive(Default)]
pub struct ImageActions {
    review: Option<Review>,
    catalog: crate::docker::image_catalog::Catalog,
    jobs: Vec<(Job, JobState)>,
    create_from_image: Option<(String, String)>,
}

impl ImageActions {
    pub(in crate::docker) fn open_tag(&mut self, id: String, source: String) {
        self.review = Some(Review {
            action: Action::Tag { id, source },
            input: String::new(),
            secret: Default::default(),
            error: None,
        });
    }

    pub(in crate::docker) fn open_push(&mut self, id: String, destination: String) {
        self.review = Some(Review {
            action: Action::Push { id, destination },
            input: String::new(),
            secret: Default::default(),
            error: None,
        });
    }

    pub fn open_pull(&mut self) {
        self.catalog = Default::default();
        self.review = Some(Review {
            action: Action::Pull,
            input: String::new(),
            secret: Default::default(),
            error: None,
        });
    }

    pub fn open_import(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Docker image archive", &["tar", "gz", "xz", "zst", "bz2"])
            .pick_file()
        {
            self.review = Some(Review {
                action: Action::Import { path },
                input: String::new(),
                secret: Default::default(),
                error: None,
            });
        }
    }

    pub fn take_create_request(&mut self) -> Option<(String, String)> {
        self.create_from_image.take()
    }

    pub fn close_review(&mut self) {
        self.review = None;
        self.catalog = Default::default();
        self.create_from_image = None;
    }

    pub fn controls(&mut self, ui: &mut Ui, view: Selection<'_>, stale: bool) {
        let id_ok = validate_id(view.id).is_ok();
        let reference = view.reference();
        let tags = view.inspect.and_then(image_tags);
        let count = tags.map(<[_]>::len);
        let tag_only = count.is_some_and(|count| count > 1);
        let in_use = view.dependents.is_some_and(|names| !names.is_empty());
        let action = Action::Remove {
            id: view.id.into(),
            reference: reference.clone(),
            tag_only,
        };
        let remove_block = if stale {
            Some("Wait for the engine connection.")
        } else if !id_ok || count.is_none() || view.dependents.is_none() {
            Some("Wait for verified image details and container dependencies.")
        } else if count.is_some_and(|count| count > 0)
            && !tags.is_some_and(|tags| {
                tags.iter()
                    .any(|tag| tag.as_str() == reference.as_deref() && reference.is_some())
            })
        {
            Some("Select a tag on this image.")
        } else if in_use && !tag_only {
            Some("This image is in use and its last tag must be kept.")
        } else {
            None
        };
        if let Some(names) = view.dependents.filter(|names| !names.is_empty()) {
            ui.colored_label(page::theme(ui).warning, format!("In use by {}", names.join(", ")));
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(id_ok && !stale, page::primary(ui, "Create Container"))
                .on_disabled_hover_text("A verified online image is required.")
                .clicked()
            {
                self.create_from_image = Some((
                    view.id.into(),
                    reference.clone().unwrap_or_else(|| view.id.into()),
                ));
            }
            if ui
                .add_enabled(id_ok && !stale, egui::Button::new("Tag"))
                .on_disabled_hover_text("A verified online image is required.")
                .clicked()
            {
                self.open_tag(
                    view.id.into(),
                    reference.clone().unwrap_or_else(|| view.id.into()),
                );
            }
            if let Some(reference) = reference
                .filter(|reference| crate::docker::registry::Destination::parse(reference).is_some())
            {
                if ui
                    .add_enabled(id_ok && !stale, egui::Button::new("Push"))
                    .on_disabled_hover_text("Wait for the engine connection.")
                    .clicked()
                {
                    self.open_push(view.id.into(), reference.clone());
                }
                if ui
                    .add_enabled(!stale, egui::Button::new("Registry login"))
                    .on_disabled_hover_text("Wait for the engine connection.")
                    .clicked()
                {
                    self.review = Some(Review {
                        action: Action::Login {
                            destination: reference,
                        },
                        input: String::new(),
                        secret: Default::default(),
                        error: None,
                    });
                }
            }
            if ui
                .add_enabled(id_ok && !stale, egui::Button::new("Export"))
                .on_disabled_hover_text("A verified online image is required.")
                .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("image.tar")
                    .add_filter("Docker image archive", &["tar"])
                    .save_file()
                {
                    self.review = Some(Review {
                        action: Action::Export {
                            path,
                            id: view.id.into(),
                            reference: view.reference().unwrap_or_else(|| view.id.into()),
                        },
                        input: String::new(),
                        secret: Default::default(),
                        error: None,
                    });
                }
            }
            if ui
                .add_enabled(remove_block.is_none(), egui::Button::new(action.label()).fill(page::theme(ui).danger_subtle))
                .on_disabled_hover_text(remove_block.unwrap_or_default())
                .clicked()
            {
                self.review = Some(Review {
                    action,
                    input: String::new(),
                    secret: Default::default(),
                    error: None,
                });
            }
        });
    }

    /// Returns true when a job on this engine reaches a new terminal state.
    pub fn render(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        stale: bool,
    ) -> bool {
        let target = engine.job_target();
        let mut refreshed = false;
        let mut latest = None;
        for (job, prior) in &mut self.jobs {
            let snapshot = job.snapshot();
            if snapshot.target != target {
                continue;
            }
            if matches!(snapshot.state, JobState::Queued | JobState::Running) {
                ui.ctx().request_repaint_after(Duration::from_millis(250));
            } else if snapshot.state != *prior {
                refreshed = true;
            }
            *prior = snapshot.state;
            latest = Some(snapshot);
        }
        if let Some(job) = latest {
            let status = match job.state {
                JobState::Queued => "Queued",
                JobState::Running => "Running",
                JobState::Succeeded => "Succeeded",
                JobState::Failed => "Failed",
                JobState::Canceled => "Canceled",
                JobState::Unknown => "Outcome unknown. Refresh before retrying.",
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Image {} · {status}", job.operation));
                if job.state == JobState::Failed && !job.output.is_empty() {
                    ui.colored_label(
                        page::theme(ui).danger,
                        job.output
                            .lines()
                            .last()
                            .unwrap_or("Docker reported an error."),
                    );
                }
            });
        }
        let Some(review) = &mut self.review else {
            return refreshed;
        };
        let mut close = false;
        let mut job = None;
        let dialog = page::dialog(ui.ctx(), "docker-image-action", review.action.label());
        let dialog = if matches!(review.action, Action::Pull) {
            dialog.vscroll(true).max_height((ui.ctx().screen_rect().height() - 72.0).max(170.0))
        } else {
            dialog
        };
        dialog
            .show(ui.ctx(), |ui| {
                page::dialog_style(ui);
                ui.label(RichText::new(engine_name).color(page::theme(ui).text_muted));
                match &review.action {
                    Action::Pull => {
                        self.catalog.render(ui, engine, &mut review.input);
                        ui.separator();
                        ui.label("Image reference");
                        ui.add(
                            egui::TextEdit::singleline(&mut review.input).hint_text("nginx:alpine"),
                        ).on_hover_text(&review.input);
                    }
                    Action::Push { destination, .. } | Action::Login { destination } => {
                        if let Some(target) = crate::docker::registry::Destination::parse(destination) {
                            ui.label(format!("Registry: {}", target.registry));
                            ui.label(format!("Repository: {}", target.repository));
                            ui.label(format!("Tag: {}", target.tag));
                        }
                        if matches!(review.action, Action::Login { .. }) {
                            ui.label("Username");
                            ui.add(egui::TextEdit::singleline(&mut review.input));
                            ui.label("Password or access token");
                            let mut edit = egui::TextEdit::singleline(&mut *review.secret)
                                .password(true).char_limit(480).show(ui);
                            edit.state.clear_undoer();
                            ui.label(RichText::new("Docker saves the login using the credential settings on this machine.").color(page::theme(ui).text_muted));
                        }
                    }
                    Action::Import { path } => {
                        ui.label("Load this archive into the selected engine.");
                        ui.label(path.display().to_string());
                        ui.colored_label(page::theme(ui).warning, "Existing tags in the archive may replace tags on this engine.");
                    }
                    Action::Export { path, reference, .. } => {
                        ui.label(format!("Image: {reference}"));
                        ui.label(path.display().to_string());
                        ui.label("Choose a new file. The archive preserves the image ID. Apply a tag after import.");
                    }
                    Action::Tag { source, .. } => {
                        ui.label(format!("Source image: {source}"));
                        ui.label("New repository and tag");
                        ui.add(
                            egui::TextEdit::singleline(&mut review.input)
                                .hint_text("my-image:latest"),
                        );
                    }
                    Action::Remove {
                        id,
                        reference,
                        tag_only,
                    } => {
                        ui.label(reference.as_deref().unwrap_or(id));
                        if *tag_only {
                            ui.label("Docker will keep the other tags and image layers.");
                        } else {
                            ui.colored_label(
                                page::theme(ui).warning,
                                "This removes the image from the selected engine.",
                            );
                        }
                    }
                }
                if let Some(error) = &review.error {
                    ui.colored_label(page::theme(ui).danger, error);
                }
                if stale {
                    ui.colored_label(page::theme(ui).warning, "Wait for the engine connection.");
                }
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                    if ui
                        .add_enabled(!stale, if matches!(review.action, Action::Pull) {
                            page::primary(ui, review.action.label())
                        } else {
                            egui::Button::new(review.action.label())
                        })
                        .clicked()
                    {
                        match submit(engine, queue, &review.action, review.input.trim(), std::mem::take(&mut review.secret)) {
                            Ok(queued) => {
                                job = Some(queued);
                                close = true;
                            }
                            Err(error) => review.error = Some(error),
                        }
                    }
                });
            });
        if close {
            self.review = None;
            self.catalog = Default::default();
        }
        if let Some(job) = job {
            self.jobs.push((job, JobState::Queued));
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        refreshed
    }
}

fn submit(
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

fn image_tags(image: &serde_json::Value) -> Option<&[serde_json::Value]> {
    match image.get("RepoTags")? {
        serde_json::Value::Null => Some(&[]),
        serde_json::Value::Array(tags)
            if tags
                .iter()
                .all(|tag| tag.as_str().is_some_and(valid_reference)) =>
        {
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
    fn image_operands_cannot_be_cli_options_or_multiword() {
        assert!(valid_reference("registry.example:5000/team/app:v1"));
        assert!(!valid_reference("--force"));
        assert!(!valid_reference("app v1"));
    }
}
