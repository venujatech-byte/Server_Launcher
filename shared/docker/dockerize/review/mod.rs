//! Own the Dockerize dialog state and apply asynchronous review results.

mod build;
mod files;
mod form;
mod preview;
mod ssh_project;
#[cfg(test)]
mod tests;

pub use ssh_project::SshProject;
use files::{FileReview, SaveFile};
use form::dev_command_json;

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

pub use crate::docker::builds::ServerConsole;
use crate::config::SshRemoteHost;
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
                        crate::docker::registry::Destination::parse(&tag).map_or(String::new(), |_| tag)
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
        let mut open = true;
        let mut cancel = false;
        let viewport = ctx.screen_rect().size();
        egui::Window::new("Review project for Dockerize")
            .id(egui::Id::new("dockerize-project-review"))
            .open(&mut open)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .fixed_size(egui::vec2(
                (viewport.x - 44.0).clamp(250.0, 850.0),
                (viewport.y - 76.0).clamp(180.0, 565.0),
            ))
            .frame(card(page::theme_for(ctx).bg_card))
            .show(ctx, |ui| {
                page::match_widgets(ui);
                egui::ScrollArea::vertical()
                    .max_height((viewport.y - 128.0).clamp(140.0, 525.0))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(
                                "Confirm the detected setup before creating Docker files.",
                            )
                            .color(page::theme(ui).text_muted),
                        );
                        ui.add_space(8.0);
                        if ui.available_width() >= 610.0 {
                            let available = ui.available_width() - ui.spacing().item_spacing.x;
                            let left = available * 0.64;
                            ui.horizontal_top(|ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(left, 0.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        ui.set_max_width(left);
                                        self.form(ui, hosts);
                                    },
                                );
                                cancel = ui
                                    .allocate_ui_with_layout(
                                        egui::vec2(available - left, 0.0),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            ui.set_max_width(available - left);
                                            self.summary(ui, hosts, docker)
                                        },
                                    )
                                    .inner;
                            });
                        } else {
                            self.form(ui, hosts);
                            ui.add_space(8.0);
                            cancel = self.summary(ui, hosts, docker);
                        }
                        if let Some(error) = &self.error {
                            ui.colored_label(page::theme(ui).danger, error);
                        }
                        self.show_preview(ui, hosts, docker);
                        self.show_result(ui, hosts, docker);
                    });
            });
        open && !cancel && self.handoff_machine.is_none()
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
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(page::theme(ui).text_muted, caption);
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
    });
    *id != previous
}
