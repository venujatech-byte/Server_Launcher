//! Action buttons and availability checks for the selected image.

use super::{Action, ImageActions};
use crate::docker::{images::mutation::TagReview, page};
use egui::{RichText, Ui};

const WAIT: &str = "Wait for the engine connection.";
const VERIFY: &str = "A verified online image is required.";

pub struct Selection<'a> {
    pub ready: bool,
    pub id: &'a str,
    pub reference: Option<&'a str>,
    pub(in crate::docker::images) tags: Option<TagReview>,
    pub dependents: Option<&'a [String]>,
}

impl ImageActions {
    pub(in crate::docker::images) fn create_button(&mut self, ui: &mut Ui, view: &Selection<'_>) {
        if page::action_clicked(
            ui, view.ready,
            page::focus_button(page::primary(ui, &format!("{}  Create Container", crate::lucide::BOX))),
            VERIFY,
        ) {
            self.create_from_image = Some((view.id.into(), view.reference.unwrap_or(view.id).into()));
        }
    }

    pub fn controls(&mut self, ui: &mut Ui, view: Selection<'_>, stale: bool) {
        let source = view.reference.unwrap_or(view.id);
        let action = |ui: &mut Ui, icon: &str, label: &str, reason: &str| {
            page::action_clicked(ui, view.ready, egui::Button::new(format!("{icon}  {label}")), reason)
        };
        let tag_only = view.tags.is_some_and(|review| review.tag_only);
        let in_use = view.dependents.is_some_and(|names| !names.is_empty());
        let remove_block = if stale {
            Some(WAIT)
        } else if !view.ready || view.tags.is_none() || view.dependents.is_none() {
            Some("Wait for verified image details and container dependencies.")
        } else if view.tags.is_some_and(|review| !review.selectable) {
            Some("Select a tag on this image.")
        } else if in_use && !tag_only {
            Some("This image is in use and its last tag must be kept.")
        } else {
            None
        };
        ui.horizontal_wrapped(|ui| {
            if action(ui, crate::lucide::TAG, "Tag", VERIFY) {
                self.open_tag(view.id.into(), source.into());
            }
            if let Some(reference) = view.reference.filter(|reference| {
                crate::docker::registry::Destination::parse(reference).is_some()
            }) {
                if action(ui, crate::lucide::UPLOAD, "Push", WAIT) {
                    self.open_push(view.id.into(), reference.into());
                }
                if page::action_clicked(ui, !stale, egui::Button::new("Registry login"), WAIT) {
                    self.open(Action::Login { destination: reference.into() });
                }
            }
            if action(ui, crate::lucide::DOWNLOAD, "Export", VERIFY) {
                if let Some(path) = crate::file_picker::FileDialog::new()
                    .set_file_name("image.tar")
                    .add_filter("Docker image archive", &["tar"])
                    .save_file()
                {
                    self.open(Action::Export {
                        path,
                        id: view.id.into(),
                        reference: source.into(),
                    });
                }
            }
            if page::action_clicked(
                ui, remove_block.is_none(),
                egui::Button::new(
                    RichText::new(format!("{}  {}", crate::lucide::TRASH, Action::removal_label(tag_only)))
                        .color(page::theme(ui).danger),
                )
                .fill(page::theme(ui).danger_subtle),
                remove_block.unwrap_or_default(),
            ) {
                self.open(Action::Remove {
                    id: view.id.into(),
                    reference: view.reference.map(str::to_owned),
                    tag_only,
                });
            }
        });
    }
}
