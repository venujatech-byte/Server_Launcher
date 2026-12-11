//! Review image mutations and pass them to the engine job queue.

pub(in crate::docker) use super::mutation::valid_reference;
use super::{
    catalog::Catalog,
    dialog_confirm_remove, dialog_export, dialog_import, dialog_login, dialog_pull_image,
    dialog_push, dialog_tag,
    mutation::{image_tags, submit},
};
use crate::docker::{
    images::validate_id,
    jobs::{Job, JobQueue, JobState},
    page,
    ui_kit::{form_dialog, form_header},
    Engine,
};
use egui::{RichText, Ui};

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
pub(super) enum Action {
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
    catalog: Catalog,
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

    pub(super) fn create_button(&mut self, ui: &mut Ui, view: &Selection<'_>, stale: bool) {
        if ui
            .add_enabled(
                validate_id(view.id).is_ok() && !stale,
                page::focus_button(page::primary(
                    ui,
                    &format!("{}  Create Container", crate::lucide::BOX),
                )),
            )
            .on_disabled_hover_text("A verified online image is required.")
            .clicked()
        {
            self.create_from_image = Some((
                view.id.into(),
                view.reference().unwrap_or_else(|| view.id.into()),
            ));
        }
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
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    id_ok && !stale,
                    egui::Button::new(format!("{}  Tag", crate::lucide::TAG)),
                )
                .on_disabled_hover_text("A verified online image is required.")
                .clicked()
            {
                self.open_tag(
                    view.id.into(),
                    reference.clone().unwrap_or_else(|| view.id.into()),
                );
            }
            if let Some(reference) = reference.filter(|reference| {
                crate::docker::registry::Destination::parse(reference).is_some()
            }) {
                if ui
                    .add_enabled(
                        id_ok && !stale,
                        egui::Button::new(format!("{}  Push", crate::lucide::UPLOAD)),
                    )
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
                .add_enabled(
                    id_ok && !stale,
                    egui::Button::new(format!("{}  Export", crate::lucide::DOWNLOAD)),
                )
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
                .add_enabled(
                    remove_block.is_none(),
                    egui::Button::new(
                        RichText::new(format!("{}  {}", crate::lucide::TRASH, action.label()))
                            .color(page::theme(ui).danger),
                    )
                    .fill(page::theme(ui).danger_subtle),
                )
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
            if !matches!(snapshot.state, JobState::Queued | JobState::Running)
                && snapshot.state != *prior
            {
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
        let pull = matches!(review.action, Action::Pull);
        if !pull {
            self.catalog = Default::default();
        }
        let compact_form = match review.action {
            Action::Tag { .. } => Some(("docker-image-tag", "Tag image")),
            Action::Push { .. } => Some(("docker-image-push", "Push image")),
            Action::Login { .. } => Some(("docker-image-login", "Registry login")),
            _ => None,
        };
        let themed_form = pull || compact_form.is_some();
        let dialog = if pull {
            form_dialog(ui.ctx(), "docker-image-pull", "Pull image", 500.0)
        } else if let Some((id, title)) = compact_form {
            form_dialog(ui.ctx(), id, title, 410.0)
        } else {
            page::dialog(ui.ctx(), "docker-image-action", review.action.label())
        };
        dialog.show(ui.ctx(), |ui| {
            if themed_form {
                let title = compact_form.map_or("Pull image", |(_, title)| title);
                close = form_header(ui, title, engine_name, true);
            } else {
                page::dialog_style(ui);
                ui.label(RichText::new(engine_name).color(page::theme(ui).text_muted));
            }
            match &review.action {
                Action::Pull => {
                    let body_height = (ui.ctx().screen_rect().height() - 175.0).max(110.0);
                    egui::ScrollArea::vertical()
                        .min_scrolled_height(body_height)
                        .max_height(body_height)
                        .show(ui, |ui| {
                            dialog_pull_image::render(
                                ui,
                                engine,
                                &mut self.catalog,
                                &mut review.input,
                            )
                        });
                }
                Action::Push { destination, .. } => dialog_push::render(ui, destination),
                Action::Login { destination } => {
                    dialog_login::render(ui, destination, &mut review.input, &mut review.secret)
                }
                Action::Import { path } => dialog_import::render(ui, path),
                Action::Export {
                    path, reference, ..
                } => dialog_export::render(ui, path, reference),
                Action::Tag { source, .. } => dialog_tag::render(ui, source, &mut review.input),
                Action::Remove {
                    id,
                    reference,
                    tag_only,
                } => {
                    dialog_confirm_remove::render(
                        ui,
                        reference.as_deref().unwrap_or(id),
                        *tag_only,
                    );
                }
            }
            if let Some(error) = &review.error {
                ui.colored_label(page::theme(ui).danger, error);
            }
            if stale {
                ui.colored_label(page::theme(ui).warning, "Wait for the engine connection.");
            }
            if compact_form.is_some() {
                ui.add_space(5.0);
            }
            let layout = if themed_form {
                egui::Layout::right_to_left(egui::Align::Center)
            } else {
                egui::Layout::left_to_right(egui::Align::Center)
            };
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                layout,
                |ui| {
                    if !themed_form && ui.button("Cancel").clicked() {
                        close = true;
                    }
                    let pull_label = format!("{}  Pull image", crate::lucide::DOWNLOAD);
                    if ui
                        .add_enabled(
                            !stale,
                            page::focus_button(if pull {
                                page::primary(ui, &pull_label)
                            } else if themed_form {
                                page::primary(ui, review.action.label())
                            } else {
                                egui::Button::new(review.action.label())
                            }),
                        )
                        .clicked()
                    {
                        match submit(
                            engine,
                            queue,
                            &review.action,
                            review.input.trim(),
                            std::mem::take(&mut review.secret),
                        ) {
                            Ok(queued) => {
                                job = Some(queued);
                                close = true;
                            }
                            Err(error) => review.error = Some(error),
                        }
                    }
                    if themed_form && ui.button("Cancel").clicked() {
                        close = true;
                    }
                },
            );
        });
        if close {
            self.review = None;
            self.catalog = Default::default();
        }
        if let Some(job) = job {
            self.jobs.push((job, JobState::Queued));
        }
        refreshed
    }
}
