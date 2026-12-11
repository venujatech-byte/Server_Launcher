//! Browse public Docker Hub repositories and fill the existing pull review.

use crate::docker::{
    containers::{poll, spawn},
    images::validate_id,
    page, Engine,
};
use egui::Ui;
use serde::Deserialize;
use std::{
    process::{Command, Stdio},
    sync::mpsc::Receiver,
    time::Duration,
};

#[derive(Deserialize)]
struct Repository {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "IsOfficial")]
    official: String,
}

impl Repository {
    fn official(&self) -> bool {
        self.official == "true" || self.official == "[OK]"
    }
}

#[derive(Deserialize)]
struct Tag {
    name: String,
    digest: Option<String>,
    #[serde(default)]
    images: Vec<Platform>,
}

#[derive(Deserialize)]
struct Platform {
    os: Option<String>,
    architecture: Option<String>,
}

struct Tags {
    platform: Option<(String, String)>,
    tags: Vec<Tag>,
}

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

fn search_hub(engine: &Engine, query: &str) -> Result<Vec<Repository>, String> {
    let output = engine
        .read(
            "search",
            &["--limit", "20", "--format", "{{json .}}", "--", query],
        )
        .map_err(|_| {
            "Could not search Docker Hub from this engine. You can still enter an image reference."
                .to_owned()
        })?;
    let mut rows = output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(serde_json::from_str::<Repository>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Docker returned unreadable search results.".to_owned())?;
    rows.retain(|row| canonical_repository(&row.name).is_some());
    rows.sort_by_key(|row| !row.official());
    Ok(rows)
}

fn canonical_repository(name: &str) -> Option<String> {
    let (namespace, repo) = name.split_once('/').unwrap_or(("library", name));
    let component = |part: &str| {
        !part.is_empty()
            && part.len() <= 128
            && part.as_bytes()[0].is_ascii_alphanumeric()
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b))
    };
    (component(namespace) && component(repo)).then(|| format!("{namespace}/{repo}"))
}

fn tag_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && (name.as_bytes()[0].is_ascii_alphanumeric() || name.starts_with('_'))
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

fn load_tags(engine: &Engine, repository: &str, exact: Option<&str>) -> Result<Tags, String> {
    let repository = canonical_repository(repository).ok_or("Invalid Docker Hub repository.")?;
    let (namespace, name) = repository
        .split_once('/')
        .ok_or("Invalid Docker Hub repository.")?;
    let base = format!("https://hub.docker.com/v2/namespaces/{namespace}/repositories/{name}/tags");
    let url = match exact {
        Some(tag) if tag_name(tag) => format!("{base}/{tag}"),
        Some(_) => return Err("Invalid Docker tag.".into()),
        None => format!("{base}?page_size=20"),
    };
    let mut curl = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    #[cfg(windows)]
    crate::commands::hide_console(&mut curl);
    curl.args([
        "--disable",
        "--silent",
        "--show-error",
        "--fail",
        "--proto",
        "=https",
        "--max-time",
        "12",
        "--max-filesize",
        "1048576",
        "--",
        &url,
    ])
    .stdin(Stdio::null());
    let output = crate::docker::transport::capture::output(curl, Duration::from_secs(14), None, None)
        .map_err(|_| {
            "Could not look up Docker Hub tags. Check the connection and that curl is installed."
                .to_owned()
        })?;
    if !output.status.success() {
        return Err(
            "Docker Hub did not return tags. Check the repository or exact tag and try again."
                .into(),
        );
    }
    #[derive(Deserialize)]
    struct TagPage {
        results: Vec<Tag>,
    }
    let tags = if exact.is_some() {
        serde_json::from_slice::<Tag>(&output.stdout).map(|tag| vec![tag])
    } else {
        serde_json::from_slice::<TagPage>(&output.stdout).map(|page| page.results)
    }
    .map_err(|_| "Docker Hub returned unreadable tags.".to_owned())?
    .into_iter()
    .filter(|tag| tag_name(&tag.name) && exact.is_none_or(|expected| tag.name == expected))
    .collect();
    let platform = engine
        .read("version", &["--format", "{{.Server.Os}}/{{.Server.Arch}}"])
        .ok()
        .and_then(|server| {
            let (os, arch) = server.trim().split_once('/')?;
            Some((os.to_owned(), arch.to_owned()))
        });
    Ok(Tags { platform, tags })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_catalog_paths_cannot_change_hosts_or_request_parameters() {
        assert_eq!(
            canonical_repository("nginx").as_deref(),
            Some("library/nginx")
        );
        assert_eq!(
            canonical_repository("team/test").as_deref(),
            Some("team/test")
        );
        for name in ["../nginx", "a/b/c", "repo?limit=0", "evil.test:5000/nginx"] {
            assert!(canonical_repository(name).is_none(), "{name}");
        }
        assert!(tag_name("1.29-alpine"));
        assert!(!tag_name("../latest"));
        assert!(!tag_name("tag?extra=true"));
    }
}
