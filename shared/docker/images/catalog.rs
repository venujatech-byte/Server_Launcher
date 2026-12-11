//! Browse public Docker Hub repositories and fill the existing pull review.

use super::catalog_backend::{
    canonical_repository, load_tags, search_hub, tag_name, Repository, Tags,
};
use crate::docker::ui_kit::{chip, form_label, requests::Read};
use crate::docker::{
    images::validate_id,
    page, Engine,
};
use egui::{RichText, Ui};

#[derive(Default)]
pub(in crate::docker) struct Catalog {
    query: String,
    search: Option<Read<Vec<Repository>>>,
    repositories: Option<Result<Vec<Repository>, String>>,
    repository: Option<String>,
    exact_tag: String,
    pending_tags: Option<Read<Tags>>,
    tags: Option<Result<Tags, String>>,
}

impl Catalog {
    pub(in crate::docker) fn render(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        reference: &mut String,
    ) {
        if let Some(result) = Read::poll(&mut self.search) {
            self.repositories = Some(result);
        }
        if let Some(result) = Read::poll(&mut self.pending_tags) {
            self.tags = Some(result);
        }

        ui.strong("Search Docker Hub");
        let search = ui
            .horizontal(|ui| {
                let width = (ui.available_width() - 78.0).max(60.0);
                let edit = ui.add_sized(
                    [width, ui.spacing().interact_size.y],
                    crate::docker::ui_kit::text_input(
                        ui,
                        egui::TextEdit::singleline(&mut self.query),
                        format!("{}  nginx, alpine, or nginx:alpine", crate::lucide::SEARCH),
                    )
                    .desired_width(f32::INFINITY)
                    .char_limit(128),
                );
                let p = page::theme(ui);
                let submit = ui
                    .add_enabled(
                        self.search.is_none() && !self.query.trim().is_empty(),
                        page::focus_button(
                            egui::Button::new(RichText::new("Search").color(p.info))
                                .fill(p.info_subtle),
                        ),
                    )
                    .clicked();
                submit
                    || (edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)))
            })
            .inner;
        if search && self.search.is_none() && !self.query.trim().is_empty() {
            let query = self.query.trim().to_owned();
            self.repositories = None;
            self.repository = None;
            self.pending_tags = None;
            self.tags = None;
            if let Some((repository, tag)) = query.split_once(':').and_then(|(name, tag)| {
                Some((canonical_repository(name)?, tag)).filter(|(_, tag)| tag_name(tag))
            }) {
                self.repository = Some(repository.clone());
                self.exact_tag = tag.to_owned();
                self.start_tags(ui, engine, repository, Some(tag.to_owned()));
            } else {
                self.search = Some(Read::start(ui, engine, move |engine, cancel| {
                    search_hub(&engine, &query, cancel)
                }));
            }
        }
        if self.search.is_some() {
            ui.spinner();
        }

        let mut selected = None;
        match &self.repositories {
            Some(Ok(repositories)) if repositories.is_empty() => {
                ui.label("No matching repositories.");
            }
            Some(Ok(repositories)) => {
                egui::ScrollArea::vertical()
                    .id_salt("docker-hub-repositories")
                    .max_height(115.0)
                    .show(ui, |ui| {
                        let p = page::theme(ui);
                        let row_height = 2.0 * ui.text_style_height(&egui::TextStyle::Body)
                            + ui.spacing().item_spacing.y;
                        for (index, repository) in repositories.iter().enumerate() {
                            let Some(name) = canonical_repository(&repository.name) else {
                                continue;
                            };
                            let display = name.strip_prefix("library/").unwrap_or(&name);
                            let is_selected = self.repository.as_deref() == Some(&name);
                            if page::table_row(
                                ui,
                                &name,
                                display,
                                index,
                                is_selected,
                                true,
                                row_height,
                                |ui| {
                                    chip(ui, crate::lucide::BOX, p.info);
                                    let width = (ui.available_width() - 22.0).max(20.0);
                                    page::column(ui, width, row_height, |ui| {
                                        ui.horizontal(|ui| {
                                            let badge =
                                                if repository.official() { 54.0 } else { 0.0 };
                                            let font = egui::TextStyle::Body.resolve(ui.style());
                                            let title_width = ui
                                                .painter()
                                                .layout_no_wrap(
                                                    display.to_owned(),
                                                    font,
                                                    p.text_primary,
                                                )
                                                .size()
                                                .x
                                                + 5.0;
                                            let label =
                                                egui::Label::new(RichText::new(display).strong())
                                                    .truncate();
                                            page::table_label(
                                                ui,
                                                title_width
                                                    .min((ui.available_width() - badge).max(18.0)),
                                                label,
                                            )
                                            .on_hover_text(display);
                                            if repository.official() {
                                                chip(ui, "Official", p.success);
                                            }
                                        });
                                        if !repository.description.trim().is_empty() {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&repository.description)
                                                        .small()
                                                        .color(p.text_muted),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(&repository.description);
                                        }
                                    });
                                    if is_selected {
                                        ui.colored_label(p.accent_text, crate::lucide::CHECK);
                                    }
                                },
                            ) {
                                selected = Some(name);
                            }
                        }
                    });
            }
            Some(Err(error)) => {
                ui.colored_label(page::theme(ui).warning, error);
            }
            None => {}
        }
        if let Some(repository) = selected {
            self.repository = Some(repository.clone());
            self.exact_tag.clear();
            self.start_tags(ui, engine, repository, None);
        }

        let Some(repository) = self.repository.clone() else {
            return;
        };
        let requested = ui
            .collapsing("Find exact tag", |ui| {
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 83.0).max(60.0);
                    let edit = ui.add_sized(
                        [width, ui.spacing().interact_size.y],
                        crate::docker::ui_kit::text_input(
                            ui,
                            egui::TextEdit::singleline(&mut self.exact_tag),
                            "Exact tag",
                        )
                        .desired_width(f32::INFINITY)
                        .char_limit(128),
                    );
                    let find = ui
                        .add_enabled(
                            self.pending_tags.is_none() && tag_name(self.exact_tag.trim()),
                            egui::Button::new("Find tag"),
                        )
                        .clicked();
                    find || (edit.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter)))
                })
                .inner
            })
            .body_returned
            .unwrap_or(false);
        if requested && self.pending_tags.is_none() && tag_name(self.exact_tag.trim()) {
            let exact = self.exact_tag.trim().to_owned();
            self.start_tags(ui, engine, repository.clone(), Some(exact));
        }
        match &self.tags {
            _ if self.pending_tags.is_some() => {
                ui.spinner();
            }
            Some(Ok(tags)) => show_tags(ui, &repository, tags, reference),
            Some(Err(error)) => {
                ui.colored_label(page::theme(ui).warning, error);
            }
            None => {}
        }
    }

    fn start_tags(&mut self, ui: &Ui, engine: &Engine, repository: String, tag: Option<String>) {
        self.tags = None;
        self.pending_tags = Some(Read::start(ui, engine, move |engine, cancel| {
            load_tags(&engine, &repository, tag.as_deref(), cancel)
        }));
    }
}

fn show_tags(ui: &mut Ui, repository: &str, data: &Tags, reference: &mut String) {
    if data.tags.is_empty() {
        form_label(ui, "No tags found.");
        return;
    }
    let p = page::theme(ui);
    let mut selected_digest = None;
    egui::ScrollArea::vertical()
        .id_salt("docker-hub-tags")
        .max_height(94.0)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                form_label(ui, "Tag");
                for tag in &data.tags {
                    let compatible = data.platform.as_ref().and_then(|(os, arch)| {
                        let mut known = tag
                            .images
                            .iter()
                            .filter_map(|p| Some((p.os.as_deref()?, p.architecture.as_deref()?)))
                            .filter(|(os, arch)| *os != "unknown" && *arch != "unknown")
                            .peekable();
                        known.peek()?;
                        Some(known.any(|platform| platform == (os.as_str(), arch.as_str())))
                    });
                    let digest = tag
                        .digest
                        .as_deref()
                        .filter(|digest| validate_id(digest).is_ok())
                        .map(|digest| format!("docker.io/{repository}@{digest}"));
                    let tagged = format!("docker.io/{repository}:{}", tag.name);
                    let selected = reference.as_str() == tagged.as_str()
                        || digest.as_deref() == Some(reference.as_str());
                    let button = egui::Button::new(RichText::new(&tag.name).color(if selected {
                        p.info
                    } else {
                        p.text_secondary
                    }))
                    .fill(if selected { p.info_subtle } else { p.bg_button })
                    .rounding(100.0)
                    .selected(selected);
                    let clicked = ui
                        .add_enabled(compatible != Some(false), page::focus_button(button))
                        .on_hover_text(if compatible.is_none() {
                            "Platform unverified"
                        } else {
                            &tagged
                        })
                        .on_disabled_hover_text("This tag does not match the engine platform.")
                        .clicked();
                    if clicked {
                        *reference = tagged;
                    }
                    if compatible != Some(false) && (selected || clicked) {
                        selected_digest = digest;
                    }
                }
            });
        });
    if let Some(digest) = selected_digest {
        if ui.button("Pin by digest").clicked() {
            *reference = digest;
        }
    }
}

#[cfg(test)]
#[test]
fn dropping_the_catalog_discards_search_and_tag_results() {
    let (search_send, search) = std::sync::mpsc::channel();
    let (tags_send, tags) = std::sync::mpsc::channel();
    let catalog = Catalog {
        search: Some(Read::from_receiver(search)),
        pending_tags: Some(Read::from_receiver(tags)),
        ..Default::default()
    };
    drop(catalog);
    assert!(search_send.send(Ok(Vec::new())).is_err());
    assert!(tags_send.send(Err("fixture".into())).is_err());
}
