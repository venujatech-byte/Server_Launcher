//! Action buttons and availability checks for the selected image.

use super::{valid_reference, Action, ImageActions};
use crate::docker::{images::{mutation::image_tags, validate_id}, page};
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

impl ImageActions {
    pub(in crate::docker::images) fn create_button(&mut self, ui: &mut Ui, view: &Selection<'_>, stale: bool) {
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
                    self.open(Action::Login { destination: reference });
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
                    self.open(Action::Export {
                        path,
                        id: view.id.into(),
                        reference: view.reference().unwrap_or_else(|| view.id.into()),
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
                self.open(action);
            }
        });
    }
}
