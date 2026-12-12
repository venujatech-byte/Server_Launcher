//! Own the Dockerize dialog state and apply asynchronous review results.

mod build;
mod files;
mod form;
mod preview;
mod recipe;
mod summary;
mod ssh_project;
#[cfg(test)]
mod tests;

use files::{FileReview, SaveFile};
use recipe::dev_command_json;
pub use ssh_project::SshProject;

use crate::docker::{
    builds::{self, ReviewedContext},
    context_upload::Manifest,
    dockerize::{self, Facts, LockStatus},
    dockerize_files::{Asset, WriteReview},
    dockerize_remote_files::{self, RemoteWriteReview},
    dockerize_templates::{self as templates, Compose, Mode, Recipe},
    jobs::{Job, JobState},
    page::{self, BuiltImageHandoff, DockerPage, ExistingBuildHandoff, ImageHandoff},
    Engine,
};

use crate::config::SshRemoteHost;
pub use crate::docker::builds::ServerConsole;
use egui::{Color32, Context, RichText, Ui};
use std::{
    collections::VecDeque,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
        Arc, Mutex,
    },
};

struct ReviewTask<T> {
    cancel: Arc<AtomicBool>,
    result: Receiver<Result<T, String>>,
}

impl<T: Send + 'static> ReviewTask<T> {
    fn start(
        ctx: &Context,
        run: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Result<Self, String> {
        let (send, result) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("dockerize-review".into())
            .spawn(move || {
                let _ = send.send(run(&worker_cancel));
                ctx.request_repaint();
            })
            .map_err(|error| format!("Could not start review: {error}"))?;
        Ok(Self { cancel, result })
    }

    fn poll(&self) -> Option<Result<T, String>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err("Dockerize review stopped unexpectedly.".into()))
            }
        }
    }
}

impl<T> Drop for ReviewTask<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Preview {
    Dockerfile,
    Steps,
}

struct BuildPlan {
    engine: Engine,
    context: ReviewedContext,
}

struct BuildResult {
    job: Job,
    machine: String,
    binding: Option<String>,
    image: String,
    create: ImageHandoff,
}

pub struct ProjectReview {
    source: String,
    directory: String,
    target: String,
    source_binding: Option<String>,
    target_binding: Option<String>,
    facts: Option<Facts>,
    detecting: Option<ReviewTask<(String, Facts)>>,
    preparing: Option<ReviewTask<BuildPlan>>,
    plan: Option<BuildPlan>,
    production: bool,
    spa: bool,
    node: String,
    output: String,
    startup: String,
    container_port: u16,
    published_port: u16,
    exposed: bool,
    image: String,
    compose: bool,
    allow_unlocked: bool,
    preview: Option<Preview>,
    reveal_preview: bool,
    error: Option<String>,
    console: ServerConsole,
    last_build: Option<BuildResult>,
    handoff_machine: Option<String>,
    save: Vec<SaveFile>,
    preparing_save: Option<ReviewTask<Vec<(Asset, RemoteWriteReview)>>>,
    save_destination: Option<String>,
}

impl ProjectReview {
    pub fn new(source: String, directory: String, console: ServerConsole) -> Self {
        let directory = if source == "local" && !directory.is_empty() {
            std::path::absolute(&directory)
                .ok()
                .and_then(|path| path.into_os_string().into_string().ok())
                .unwrap_or(directory)
        } else {
            directory
        };
        Self {
            target: source.clone(),
            source,
            directory,
            source_binding: None,
            target_binding: None,
            facts: None,
            detecting: None,
            preparing: None,
            plan: None,
            production: true,
            spa: false,
            node: templates::DEFAULT_NODE.into(),
            output: String::new(),
            startup: dev_command_json(5173),
            container_port: 5173,
            published_port: 8080,
            exposed: false,
            image: String::new(),
            compose: false,
            allow_unlocked: false,
            preview: None,
            reveal_preview: false,
            error: None,
            console,
            last_build: None,
            handoff_machine: None,
            save: Vec::new(),
            preparing_save: None,
            save_destination: None,
        }
    }

    pub fn render(
        &mut self,
        ctx: &Context,
        hosts: &[SshRemoteHost],
        docker: &mut DockerPage,
    ) -> bool {
        if self.console.strong_count() == 0 {
            return false;
        }
        self.invalidate_for_host_change(hosts);
        if let Some(result) = self.detecting.as_ref().and_then(ReviewTask::poll) {
            self.detecting = None;
            match result {
                Ok((directory, facts)) => {
                    self.directory = directory;
                    self.output = facts.output.clone().unwrap_or_default();
                    self.image = facts.name.as_ref().map_or_else(String::new, |name| {
                        let tag = format!("{}:dev", name.trim_start_matches('@'));
                        crate::docker::registry::Destination::parse(&tag)
                            .map_or(String::new(), |_| tag)
                    });
                    self.facts = Some(facts);
                }
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(result) = self.preparing.as_ref().and_then(ReviewTask::poll) {
            self.preparing = None;
            match result {
                Ok(plan) => self.plan = Some(plan),
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(result) = self.preparing_save.as_ref().and_then(ReviewTask::poll) {
            self.preparing_save = None;
            match result {
                Ok(files) => {
                    self.save = files
                        .into_iter()
                        .map(|(asset, review)| SaveFile::new(asset, FileReview::Remote(review)))
                        .collect();
                }
                Err(error) => self.error = Some(error),
            }
        }
        for file in &mut self.save {
            if let Some(result) = file.pending.as_ref().and_then(ReviewTask::poll) {
                file.pending = None;
                match result {
                    Ok(()) => file.saved = true,
                    Err(error) => self.error = Some(error),
                }
            }
        }
        let mut close = false;
        let viewport = ctx.screen_rect().size();
        let width = (viewport.x - 56.0).clamp(200.0, 960.0);
        let id = egui::Id::new("dockerize-project-review");
        crate::modals::modal_backdrop(ctx, id);
        egui::Window::new("Dockerize this project")
            .id(id)
            .title_bar(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width(width)
            .min_width(width)
            .max_width(width)
            .default_height(0.0)
            .frame(
                card(page::theme_for(ctx).bg_main)
                    .rounding(20.0)
                    .inner_margin(14.0),
            )
            .show(ctx, |ui| {
                page::match_widgets(ui);
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.set_width(width);
                let p = page::theme(ui);
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(width - 42.0);
                        ui.heading(RichText::new("Dockerize this project").strong());
                    });
                    close = ui
                        .add(page::focus_button(egui::Button::new(crate::lucide::X)))
                        .on_hover_text("Close Dockerize")
                        .clicked();
                });
                ui.add_space(4.0);
                let footer_height = if width >= 360.0 { 46.0 } else { 92.0 };
                let body_height =
                    (viewport.y - ui.min_rect().height() - footer_height - 44.0).max(75.0);
                let recipe = egui::ScrollArea::vertical()
                    .min_scrolled_height(body_height)
                    .max_height(body_height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        self.mode_tabs(ui);
                        let recipe = self.review_body(ui, hosts, docker);
                        if let Some(error) = &self.error {
                            ui.colored_label(p.danger, error);
                        }
                        if self.preview.is_some() {
                            let divider = ui.separator();
                            if std::mem::take(&mut self.reveal_preview) {
                                divider.scroll_to_me(Some(egui::Align::Min));
                            }
                        }
                        self.show_preview(ui, hosts, docker);
                        self.show_result(ui, hosts, docker);
                        recipe
                    })
                    .inner;
                ui.add_space(4.0);
                close |= self.footer(ui, hosts, docker, recipe);
            });
        !close && self.handoff_machine.is_none()
    }

    fn review_body(
        &mut self,
        ui: &mut Ui,
        hosts: &[SshRemoteHost],
        docker: &mut DockerPage,
    ) -> Result<Recipe, String> {
        if ui.available_width() < 740.0 {
            self.form(ui, hosts);
            let recipe = self.recipe();
            self.summary(ui, hosts, docker, &recipe);
            return recipe;
        }

        let width = ui.available_width() - ui.spacing().item_spacing.x;
        let summary_width = (width * 0.30).max(240.0);
        ui.horizontal_top(|ui| {
            let recipe = page::column(ui, width - summary_width, 0.0, |ui| {
                self.form(ui, hosts);
                self.recipe()
            });
            page::column(ui, summary_width, 0.0, |ui| {
                self.summary(ui, hosts, docker, &recipe);
            });
            recipe
        })
        .inner
    }

    pub fn take_handoff_machine(&mut self) -> Option<String> {
        self.handoff_machine.take()
    }

    fn invalidate_for_host_change(&mut self, hosts: &[SshRemoteHost]) {
        let binding = hosts
            .iter()
            .find(|host| host.id == self.source)
            .map(crate::docker::ssh_engine::profile_binding);
        if binding != self.source_binding {
            self.source_binding = binding;
            self.clear_detection();
        }
        let binding = hosts
            .iter()
            .find(|host| host.id == self.target)
            .map(crate::docker::ssh_engine::profile_binding);
        if binding != self.target_binding {
            self.target_binding = binding;
            self.clear_preview();
        }
    }

    fn clear_detection(&mut self) {
        self.detecting = None;
        self.facts = None;
        self.allow_unlocked = false;
        self.clear_preview();
    }

    fn clear_preview(&mut self) {
        self.preview = None;
        self.reveal_preview = false;
        self.preparing = None;
        self.plan = None;
        self.save.clear();
        self.preparing_save = None;
        self.save_destination = None;
        self.error = None;
    }
}

fn card(fill: Color32) -> egui::Frame {
    egui::Frame::none()
        .fill(fill)
        .rounding(12.0)
        .inner_margin(12.0)
}

fn show_code(ui: &mut Ui, text: &str) {
    let mut text = text;
    ui.add(
        egui::TextEdit::multiline(&mut text)
            .code_editor()
            .desired_rows(5)
            .desired_width(f32::INFINITY),
    );
}

fn machine_name(id: &str, hosts: &[SshRemoteHost]) -> String {
    if id == "local" {
        "This PC".into()
    } else {
        hosts.iter().find(|host| host.id == id).map_or_else(
            || "SSH host unavailable".into(),
            |host| format!("{} · SSH", host.name),
        )
    }
}

fn machine_picker(ui: &mut Ui, caption: &str, id: &mut String, hosts: &[SshRemoteHost]) -> bool {
    let previous = id.clone();
    egui::ComboBox::from_id_salt(caption)
        .width(122.0)
        .truncate()
        .selected_text(machine_name(id, hosts))
        .show_ui(ui, |ui| {
            ui.selectable_value(id, "local".into(), "This PC");
            for host in hosts {
                ui.selectable_value(id, host.id.clone(), format!("{} · SSH", host.name));
            }
        });
    *id != previous
}
