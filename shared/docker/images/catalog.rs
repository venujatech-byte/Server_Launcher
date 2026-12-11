//! Browse public Docker Hub repositories and fill the existing pull review.

use super::catalog_backend::{canonical_repository, load_tags, search_hub, tag_name, Repository, Tags};
use crate::docker::{
    containers::{poll, spawn},
    images::validate_id,
    page, Engine,
};
use egui::Ui;
use std::sync::mpsc::Receiver;

type Request<T> = Option<Receiver<Result<T, String>>>;

#[derive(Default)]
pub(in crate::docker) struct Catalog {
    query: String,
    search: Request<Vec<Repository>>,
    repositories: Option<Result<Vec<Repository>, String>>,
    repository: Option<String>,
    exact_tag: String,
    pending_tags: Request<Tags>,
    tags: Option<Result<Tags, String>>,
}

impl Catalog {
    pub(in crate::docker) fn render(&mut self, ui: &mut Ui, engine: &Engine, reference: &mut String) {
        if let Some(result) = poll(&mut self.search) {
            self.repositories = Some(result);
        }
        if let Some(result) = poll(&mut self.pending_tags) {
            self.tags = Some(result);
        }

        ui.label("Search Docker Hub");
        let search = ui
            .horizontal(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("nginx, alpine, or nginx:alpine")
                        .char_limit(128),
                );
                let submit = ui
                    .add_enabled(
                        self.search.is_none() && !self.query.trim().is_empty(),
                        egui::Button::new("Search"),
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
                self.search = Some(spawn(ui, engine, move |engine| search_hub(&engine, &query)));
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
                        for repository in repositories {
                            let Some(name) = canonical_repository(&repository.name) else {
                                continue;
                            };
                            let label = if repository.official() {
                                format!("{name} · Official")
                            } else {
                                name.clone()
                            };
                            if ui
                                .selectable_label(self.repository.as_deref() == Some(&name), label)
                                .clicked()
                            {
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
        ui.label(format!("Tags for {repository}"));
        let requested = ui
            .horizontal(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.exact_tag)
                        .hint_text("Exact tag")
                        .char_limit(128),
                );
                let find = ui
                    .add_enabled(
                        self.pending_tags.is_none() && tag_name(self.exact_tag.trim()),
                        egui::Button::new("Find tag"),
                    )
                    .clicked();
                find || (edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)))
            })
            .inner;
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
        self.pending_tags = Some(spawn(ui, engine, move |engine| {
            load_tags(&engine, &repository, tag.as_deref())
        }));
    }
}

fn show_tags(ui: &mut Ui, repository: &str, data: &Tags, reference: &mut String) {
    if let Some((os, arch)) = &data.platform {
        ui.label(format!("Engine platform {os}/{arch}"));
    }
    if data.tags.is_empty() {
        ui.label("No tags found.");
    }
    egui::ScrollArea::vertical()
        .id_salt("docker-hub-tags")
        .max_height(150.0)
        .show(ui, |ui| {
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
                    .filter(|digest| validate_id(digest).is_ok());
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&tag.name);
                    match compatible {
                        Some(false) => {
                            ui.label("Platform mismatch");
                        }
                        None => {
                            ui.label("Platform unverified");
                        }
                        Some(true) => {}
                    }
                    if ui
                        .add_enabled(compatible != Some(false), egui::Button::new("Use tag"))
                        .clicked()
                    {
                        *reference = format!("docker.io/{repository}:{}", tag.name);
                    }
                    if let Some(digest) = digest {
                        if ui
                            .add_enabled(
                                compatible != Some(false),
                                egui::Button::new("Pin by digest"),
                            )
                            .clicked()
                        {
                            *reference = format!("docker.io/{repository}@{digest}");
                        }
                    }
                });
            }
        });
}
