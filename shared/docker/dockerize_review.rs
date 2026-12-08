use super::{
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

pub use super::builds::ServerConsole;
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

pub struct SshProject {
    directory: String,
    logs: Arc<Mutex<VecDeque<crate::service::LogEntry>>>,
}

impl SshProject {
    pub fn new(directory: String) -> Self {
        Self {
            directory,
            logs: Default::default(),
        }
    }

    pub fn tools(
        &self,
        ui: &mut Ui,
        machine: &str,
        port: u16,
        review: &mut Option<ProjectReview>,
        palette: &crate::theme::ThemePalette,
    ) -> Option<String> {
        let mut folder = None;
        ui.horizontal_wrapped(|ui| {
            let button = |icon, label| {
                egui::Button::new(
                    RichText::new(format!("{icon} {label}"))
                        .size(11.0)
                        .color(palette.text_secondary),
                )
                .fill(palette.bg_button)
                .stroke(egui::Stroke::NONE)
                .rounding(8.0)
            };
            if ui.add(button(crate::lucide::FOLDER, "Folder")).clicked() {
                folder = Some(if self.directory.is_empty() {
                    ".".into()
                } else {
                    self.directory.clone()
                });
            }
            if ui
                .add_enabled(
                    review.is_none(),
                    button(crate::lucide::PACKAGE, "Dockerize"),
                )
                .clicked()
            {
                *review = Some(ProjectReview::new(
                    machine.into(),
                    self.directory.clone(),
                    Arc::downgrade(&self.logs),
                ));
            }
        });
        if let Ok(logs) = self.logs.lock() {
            if !logs.is_empty() {
                egui::CollapsingHeader::new("Dockerize Console")
                    .id_salt((machine, port))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt(("dockerize-console", machine, port))
                            .max_height(120.0)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                let text = logs
                                    .iter()
                                    .skip(logs.len().saturating_sub(200))
                                    .map(|line| line.text.as_ref())
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                ui.add(
                                    egui::Label::new(RichText::new(text).monospace())
                                        .selectable(true),
                                );
                            });
                    });
            }
        }
        folder
    }
}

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

struct SaveFile {
    asset: Asset,
    review: FileReview,
    approved: bool,
    saved: bool,
    pending: Option<ReviewTask<()>>,
}

enum FileReview {
    Local(WriteReview),
    Remote(RemoteWriteReview),
}

impl SaveFile {
    fn new(asset: Asset, review: FileReview) -> Self {
        Self {
            asset,
            review,
            approved: false,
            saved: false,
            pending: None,
        }
    }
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
                        super::registry::Destination::parse(&tag).map_or(String::new(), |_| tag)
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
            .map(crate::ssh_credentials::binding);
        if binding != self.source_binding {
            self.source_binding = binding;
            self.clear_detection();
        }
        let binding = hosts
            .iter()
            .find(|host| host.id == self.target)
            .map(crate::ssh_credentials::binding);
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

    fn form(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost]) {
        card(page::theme(ui).bg_subtle).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut changed = ui
                .horizontal_wrapped(|ui| {
                    let mut updated = ui
                        .selectable_value(&mut self.production, true, "Production static")
                        .changed();
                    updated |= ui
                        .selectable_value(&mut self.production, false, "Development")
                        .changed();
                    updated
                })
                .inner;
            ui.add_space(8.0);
            let source_changed = machine_picker(ui, "Source", &mut self.source, hosts);
            let directory_changed = ui
                .add(
                    egui::TextEdit::singleline(&mut self.directory)
                        .hint_text("Project folder")
                        .desired_width(f32::INFINITY),
                )
                .changed();
            if source_changed || directory_changed {
                self.source_binding = hosts
                    .iter()
                    .find(|host| host.id == self.source)
                    .map(crate::ssh_credentials::binding);
                self.clear_detection();
            }
            ui.horizontal_wrapped(|ui| {
                if self.detecting.is_some() {
                    ui.spinner();
                    ui.label("Reading project metadata");
                } else if ui.button("Detect Project").clicked() {
                    self.clear_detection();
                    self.error = self.detect(ui.ctx(), hosts).err();
                }
            });
            ui.add_space(6.0);
            if machine_picker(ui, "Build on", &mut self.target, hosts) {
                self.target_binding = hosts
                    .iter()
                    .find(|host| host.id == self.target)
                    .map(crate::ssh_credentials::binding);
                changed = true;
            }
            egui::Grid::new("dockerize-review-facts")
                .spacing([12.0, 4.0])
                .striped(true)
                .max_col_width((ui.available_width() * 0.64).max(85.0))
                .show(ui, |ui| {
                    ui.colored_label(page::theme(ui).text_muted, "Framework");
                    ui.label(self.facts.as_ref().map_or("Awaiting detection", |facts| {
                        facts.framework.unwrap_or("Unrecognized")
                    }));
                    ui.end_row();
                    ui.colored_label(page::theme(ui).text_muted, "Lock file");
                    ui.label(
                        self.facts.as_ref().map_or(
                            "Awaiting detection".into(),
                            |facts| match facts.lock {
                                LockStatus::Locked {
                                    manager: dockerize::PackageManager::Npm,
                                    file,
                                } => format!("{file} · npm ci"),
                                LockStatus::Locked { file, .. } => file.into(),
                                LockStatus::Unlocked => "No lockfile".into(),
                                LockStatus::Conflicting => "Conflicting lockfiles".into(),
                            },
                        ),
                    );
                    ui.end_row();
                    ui.colored_label(page::theme(ui).text_muted, "Node");
                    changed |= ui
                        .add(egui::TextEdit::singleline(&mut self.node).desired_width(95.0))
                        .changed();
                    ui.end_row();
                    if let Some(declared) =
                        self.facts.as_ref().and_then(|facts| facts.node.as_deref())
                    {
                        ui.colored_label(page::theme(ui).text_muted, "engines.node");
                        ui.label(declared);
                        ui.end_row();
                    }
                    if self.production {
                        ui.colored_label(page::theme(ui).text_muted, "Build command");
                        let command = self
                            .facts
                            .as_ref()
                            .and_then(|facts| facts.build_script.as_deref());
                        let label = ui.monospace(if command.is_some() {
                            "npm run build"
                        } else {
                            "—"
                        });
                        if let Some(command) = command {
                            label.on_hover_text(command);
                        }
                        ui.end_row();
                        ui.colored_label(page::theme(ui).text_muted, "Output folder");
                        changed |= ui
                            .add(egui::TextEdit::singleline(&mut self.output).desired_width(130.0))
                            .changed();
                        ui.end_row();
                    } else {
                        ui.colored_label(page::theme(ui).text_muted, "Vite port");
                        if ui
                            .add(egui::DragValue::new(&mut self.container_port).range(1..=u16::MAX))
                            .changed()
                        {
                            self.startup = dev_command_json(self.container_port);
                            changed = true;
                        }
                        ui.end_row();
                    }
                    ui.colored_label(page::theme(ui).text_muted, "Image tag");
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.image)
                                .desired_width(160.0)
                                .hint_text("my-app:dev"),
                        )
                        .changed();
                    ui.end_row();
                    ui.colored_label(page::theme(ui).text_muted, "Published port");
                    changed |= ui
                        .add(egui::DragValue::new(&mut self.published_port).range(1..=u16::MAX))
                        .changed();
                    ui.end_row();
                });
            if self.production {
                changed |= ui.checkbox(&mut self.spa, "Use SPA fallback").changed();
            } else {
                ui.colored_label(page::theme(ui).text_muted, "Startup command (JSON array)");
                changed |= ui
                    .add(
                        egui::TextEdit::multiline(&mut self.startup)
                            .code_editor()
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    )
                    .changed();
            }
            changed |= ui
                .checkbox(&mut self.exposed, "Expose on network")
                .changed();
            if self.exposed {
                ui.colored_label(
                    page::theme(ui).warning,
                    "Public · Docker port publishing can bypass host firewall rules.",
                );
            }
            changed |= ui
                .checkbox(&mut self.compose, "Include compose.yaml")
                .changed();
            if self.facts.as_ref().is_some_and(|facts| {
                facts.lock == LockStatus::Unlocked && facts.manual_reason.is_none()
            }) {
                changed |= ui
                    .checkbox(
                        &mut self.allow_unlocked,
                        "Allow npm install without a lockfile",
                    )
                    .changed();
                ui.colored_label(page::theme(ui).warning, templates::INSTALL_WARNING);
            }
            if changed {
                self.clear_preview();
            }
        });
    }

    fn summary(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost], docker: &mut DockerPage) -> bool {
        card(page::theme(ui).bg_subtle).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.heading("What will happen");
            ui.separator();
            ui.label("Generate a Dockerfile and .dockerignore for this project.");
            if self.production {
                ui.label("Build the static app and serve the reviewed output with Nginx.");
            } else {
                ui.label("Use the reviewed development command when a container starts.");
            }
            let container_port = if self.production { 80 } else { self.container_port };
            let address = if self.exposed { "0.0.0.0" } else { "127.0.0.1" };
            ui.monospace(format!("{address}:{} → {container_port}", self.published_port));
            if self.needs_upload() {
                ui.label("Upload the reviewed snapshot with common credential files and .git excluded.");
                if let Some(BuildPlan { context: ReviewedContext::Snapshot(upload), .. }) = &self.plan {
                    ui.label(format!("{} files · {} bytes to upload · {} entries excluded", upload.files.len(), upload.archive_bytes, upload.excluded));
                }
            }
            let recipe = self.recipe();
            if let Err(reason) = &recipe {
                ui.colored_label(page::theme(ui).warning, reason);
            }
            let target = self.target_allowed(hosts);
            if let Some(facts) = self.facts.as_ref().filter(|facts| facts.manual_reason.is_some() || facts.existing_dockerfile) {
                let label = if facts.existing_dockerfile { "Use existing Dockerfile in Builds" } else { "Open Builds for a manual Dockerfile" };
                if ui
                    .add_enabled(target.is_ok(), egui::Button::new(label))
                    .on_disabled_hover_text(target.as_ref().err().copied().unwrap_or_default())
                    .clicked()
                {
                    docker.queue_existing_build(ExistingBuildHandoff {
                        machine: self.target.clone(),
                        binding: self.target_binding.clone(),
                        directory: self.directory.clone(),
                        image: self.image.clone(),
                        upload: self.needs_upload(),
                    });
                    self.handoff_machine = Some(self.target.clone());
                }
            }
            if let Err(reason) = &target {
                ui.colored_label(page::theme(ui).warning, *reason);
            }
            ui.add_space(10.0);
            let action_width = egui::vec2(ui.available_width(), 0.0);
            if ui.add_enabled(recipe.is_ok(), page::primary(ui, "Review Dockerfile").min_size(action_width)).clicked() {
                self.preview = Some(Preview::Dockerfile);
            }
            if ui.add_enabled(recipe.is_ok() && target.is_ok(), egui::Button::new("Preview build steps").min_size(action_width)).clicked() {
                self.preview = Some(Preview::Steps);
                if self.plan.is_none() && self.preparing.is_none() {
                    self.error = recipe.and_then(|recipe| self.prepare_build(ui.ctx(), hosts, recipe, docker)).err();
                }
            }
            ui.colored_label(page::theme(ui).text_muted, "Saving files and building the image are separate steps. Building never starts the app.");
            ui.button("Cancel").clicked()
        }).inner
    }

    fn needs_upload(&self) -> bool {
        self.source == "local" && self.target != "local"
    }

    fn prepare_build(
        &mut self,
        ctx: &Context,
        hosts: &[SshRemoteHost],
        recipe: Recipe,
        docker: &DockerPage,
    ) -> Result<(), String> {
        self.target_allowed(hosts)?;
        let directory = self.directory.clone();
        let local_source = self.source == "local";
        let host = hosts.iter().find(|host| host.id == self.target).cloned();
        let facts = self.facts.clone().ok_or("Detect the project again.")?;
        let password = docker.sudo_password(host.as_ref());
        self.preparing = Some(ReviewTask::start(ctx, move |cancel| {
            let engine = page::discover_build_engine(host.clone(), password)?;
            builds::BuildxFeatures::probe(&engine)?;
            if cancel.load(Ordering::Acquire) {
                return Err("Build review canceled.".into());
            }
            let context = if local_source {
                let root = Path::new(&directory);
                let context = Manifest::review_recipe(root, &recipe, cancel)?;
                if dockerize::detect_local(root)? != facts {
                    return Err(
                        "Project metadata changed. Detect the project and review it again.".into(),
                    );
                }
                ReviewedContext::Snapshot(Arc::new(context))
            } else {
                let host = host.as_ref().ok_or("Choose the build machine.")?;
                if dockerize::detect_remote(host, &directory, cancel)? != (directory.clone(), facts)
                {
                    return Err(
                        "Project metadata changed. Detect the project and review it again.".into(),
                    );
                }
                ReviewedContext::SshFolder(recipe)
            };
            if cancel.load(Ordering::Acquire) {
                return Err("Build review canceled.".into());
            }
            Ok(BuildPlan { engine, context })
        })?);
        Ok(())
    }

    fn target_allowed(&self, hosts: &[SshRemoteHost]) -> Result<(), &'static str> {
        if self.target != "local" && !hosts.iter().any(|host| host.id == self.target) {
            return Err("Choose an available build machine.");
        }
        if self.source != "local" && self.target != self.source {
            return Err(
                "Build SSH sources on their source machine, or choose a local project to upload.",
            );
        }
        Ok(())
    }

    fn recipe(&self) -> Result<Recipe, String> {
        let facts = self.facts.as_ref().ok_or("Detect the project first.")?;
        if let Some(reason) = facts.manual_reason {
            return Err(reason.into());
        }
        if super::registry::Destination::parse(&self.image).is_none() {
            return Err("Enter an image tag such as my-app:dev.".into());
        }
        let startup: Vec<String>;
        let mode = if self.production {
            Mode::Production {
                output: &self.output,
                spa: self.spa,
            }
        } else {
            startup = serde_json::from_str(&self.startup)
                .map_err(|_| "Enter the startup command as a JSON string array.")?;
            Mode::Development {
                startup: &startup,
                port: self.container_port,
            }
        };
        templates::generate(
            facts,
            mode,
            &self.node,
            self.allow_unlocked,
            self.compose.then_some(Compose {
                image: &self.image,
                published_port: self.published_port,
                expose_on_network: self.exposed,
            }),
        )
    }

    fn detect(&mut self, ctx: &Context, hosts: &[SshRemoteHost]) -> Result<(), String> {
        let directory = self.directory.clone();
        let host = if self.source == "local" {
            if !Path::new(&directory).is_absolute() {
                return Err("Enter an absolute project folder on This PC.".into());
            }
            None
        } else {
            Some(
                hosts
                    .iter()
                    .find(|host| host.id == self.source)
                    .cloned()
                    .ok_or("Choose an available source machine.")?,
            )
        };
        self.detecting = Some(ReviewTask::start(ctx, move |cancel| match host {
            Some(host) => dockerize::detect_remote(&host, &directory, cancel),
            None => dockerize::detect_local(Path::new(&directory)).map(|facts| (directory, facts)),
        })?);
        Ok(())
    }

    fn show_preview(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost], docker: &mut DockerPage) {
        match self.preview {
            Some(Preview::Dockerfile) => {
                if let Ok(recipe) = self.recipe() {
                    ui.heading("Dockerfile");
                    show_code(ui, &recipe.dockerfile);
                    ui.collapsing(".dockerignore", |ui| show_code(ui, &recipe.ignore));
                    if let Some(compose) = &recipe.compose {
                        ui.collapsing("compose.yaml", |ui| show_code(ui, compose));
                    }
                    let busy = self.preparing_save.is_some()
                        || self.save.iter().any(|file| file.pending.is_some());
                    let caption = if self.source == "local" {
                        "Review files to save"
                    } else {
                        "Review files to save on This PC"
                    };
                    if self.source != "local" {
                        if let Some(host) = hosts.iter().find(|host| host.id == self.source) {
                            if ui
                                .add_enabled(!busy, egui::Button::new("Review files to save on SSH"))
                                .clicked()
                            {
                                let directory = self.directory.clone();
                                let host = host.clone();
                                let recipe = recipe.clone();
                                self.save.clear();
                                self.error = None;
                                self.save_destination = Some(format!("{} · {directory}", host.name));
                                match ReviewTask::start(ui.ctx(), move |cancel| {
                                    dockerize_remote_files::prepare(host, directory, recipe, cancel)
                                }) {
                                    Ok(task) => self.preparing_save = Some(task),
                                    Err(error) => self.error = Some(error),
                                }
                            }
                        }
                    }
                    if ui.add_enabled(!busy, egui::Button::new(caption)).clicked() {
                        let root = if self.source == "local" {
                            Some(std::path::PathBuf::from(&self.directory))
                        } else {
                            rfd::FileDialog::new().pick_folder()
                        };
                        if let Some(root) = root {
                            self.save.clear();
                            self.save_destination = Some(format!("This PC · {}", root.display()));
                            self.error = self.prepare_save(&root, recipe).err();
                        }
                    }
                    if self.preparing_save.is_some() {
                        ui.spinner();
                        ui.label("Reading existing files on the source machine.");
                    }
                    if let Some(destination) = self
                        .save_destination
                        .as_ref()
                        .filter(|_| !self.save.is_empty())
                    {
                        ui.label(destination);
                    }
                    for file in &mut self.save {
                        ui.group(|ui| {
                            ui.label(file.asset.name());
                            if file.saved {
                                ui.colored_label(page::theme(ui).success, "Saved");
                                return;
                            }
                            if file.pending.is_some() {
                                ui.spinner();
                                ui.label("Saving…");
                                return;
                            }
                            let diff = match &file.review {
                                FileReview::Local(review) => review.diff(),
                                FileReview::Remote(review) => review.diff(),
                            };
                            if let Some(diff) = &diff {
                                ui.collapsing("File changes", |ui| show_code(ui, diff));
                                ui.checkbox(
                                    &mut file.approved,
                                    "Replace this file with the reviewed version",
                                );
                            }
                            if ui
                                .add_enabled(
                                    !busy && (diff.is_none() || file.approved),
                                    egui::Button::new("Save file"),
                                )
                                .clicked()
                            {
                                self.error = None;
                                match &file.review {
                                    FileReview::Local(review) => match review.apply(file.approved) {
                                        Ok(()) => file.saved = true,
                                        Err(error) => self.error = Some(error),
                                    },
                                    FileReview::Remote(review) => {
                                        let review = review.clone();
                                        let approved = file.approved;
                                        match ReviewTask::start(ui.ctx(), move |_| review.apply(approved)) {
                                            Ok(task) => file.pending = Some(task),
                                            Err(error) => self.error = Some(error),
                                        }
                                    }
                                }
                            }
                        });
                    }
                }
            }
            Some(Preview::Steps) => {
                ui.heading("Build steps");
                ui.label(format!(
                    "Read {} on {}.",
                    self.directory,
                    machine_name(&self.source, hosts)
                ));
                if self.preparing.is_some() {
                    ui.spinner();
                    ui.label("Checking the build engine and reviewing the context.");
                }
                let Some(plan) = &self.plan else { return };
                if let ReviewedContext::Snapshot(upload) = &plan.context {
                    ui.collapsing(
                        format!("Review {} context paths", upload.files.len()),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("dockerize-upload-paths")
                                .max_height(140.0)
                                .show_rows(ui, 16.0, upload.files.len(), |ui, rows| {
                                    for path in &upload.files[rows] {
                                        ui.monospace(path);
                                    }
                                });
                        },
                    );
                } else {
                    ui.label("Buildx will read the SSH project folder when the job runs, using its effective ignore rules and the generated exclusions.");
                }
                ui.label(format!(
                    "Build and load {} on {} · {}.",
                    self.image,
                    machine_name(&self.target, hosts),
                    plan.engine.target().context()
                ));
                let busy = self.last_build.as_ref().is_some_and(|build| {
                    matches!(
                        build.job.snapshot().state,
                        JobState::Queued | JobState::Running
                    )
                });
                if ui
                    .add_enabled(!busy, page::primary(ui, "Build Image"))
                    .on_disabled_hover_text("A Dockerize build is already active.")
                    .clicked()
                {
                    match docker.submit_dockerize(
                        plan.engine.clone(),
                        self.directory.clone(),
                        self.image.clone(),
                        plan.context.clone(),
                        (self.console.clone(), ui.ctx().clone()),
                    ) {
                        Ok(job) => {
                            self.last_build = Some(BuildResult {
                                job,
                                machine: self.target.clone(),
                                binding: self.target_binding.clone(),
                                image: self.image.clone(),
                                create: ImageHandoff::Create {
                                    published: self.published_port,
                                    container: if self.production {
                                        80
                                    } else {
                                        self.container_port
                                    },
                                    exposed: self.exposed,
                                },
                            });
                            self.error = None;
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
            }
            None => {}
        }
    }

    fn prepare_save(&mut self, root: &Path, recipe: Recipe) -> Result<(), String> {
        let ignore = if root
            .join(Asset::RecipeIgnore.name())
            .symlink_metadata()
            .is_ok()
        {
            Asset::RecipeIgnore
        } else {
            Asset::Ignore
        };
        let mut files = vec![
            (Asset::Dockerfile, recipe.dockerfile),
            (ignore, recipe.ignore),
        ];
        if let Some(compose) = recipe.compose {
            files.push((Asset::Compose, compose));
        }
        self.save = files
            .into_iter()
            .map(|(asset, text)| {
                Ok(SaveFile::new(
                    asset,
                    FileReview::Local(WriteReview::prepare(root, asset, text)?),
                ))
            })
            .collect::<Result<_, String>>()?;
        Ok(())
    }

    fn show_result(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost], docker: &mut DockerPage) {
        let Some(build) = &self.last_build else {
            return;
        };
        let snapshot = build.job.snapshot();
        ui.heading("Build result");
        ui.label(format!(
            "{} · {} · {}",
            build.image,
            snapshot.target.label(),
            builds::state(snapshot.state)
        ));
        if matches!(snapshot.state, JobState::Queued | JobState::Running) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
            if let Some(progress) = build.job.build_progress() {
                ui.label(progress);
            }
            if ui.button("Cancel Build").clicked() {
                build.job.cancel();
            }
        } else if !snapshot.output.is_empty() {
            show_code(ui, &snapshot.output);
        }
        let Some(id) = build.job.built_image() else {
            return;
        };
        ui.monospace(&id);
        let binding = hosts
            .iter()
            .find(|host| host.id == build.machine)
            .map(crate::ssh_credentials::binding);
        let available = build.machine == "local" || binding.is_some() && binding == build.binding;
        ui.horizontal_wrapped(|ui| {
            for (label, action) in [
                ("View Image", ImageHandoff::View),
                ("Create Container", build.create),
                ("Tag", ImageHandoff::Tag),
                ("Push", ImageHandoff::Push),
            ] {
                if ui
                    .add_enabled(available, egui::Button::new(label))
                    .on_disabled_hover_text(
                        "The original SSH profile is unavailable or has changed.",
                    )
                    .clicked()
                {
                    docker.queue_image_handoff(BuiltImageHandoff {
                        machine: build.machine.clone(),
                        binding: build.binding.clone(),
                        target: snapshot.target.clone(),
                        id: id.clone(),
                        tag: build.image.clone(),
                        action,
                    });
                    self.handoff_machine = Some(build.machine.clone());
                }
            }
        });
    }
}

fn dev_command_json(port: u16) -> String {
    serde_json::to_string(&templates::development_startup(port)).unwrap()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_prefills_the_owner_machine_and_saved_folder() {
        let logs = Arc::new(Mutex::new(VecDeque::new()));
        let local = ProjectReview::new("local".into(), ".".into(), Arc::downgrade(&logs));
        assert!(Path::new(&local.directory).is_absolute());
        assert_eq!(local.target, local.source);

        let remote = SshProject::new("~/workspace/my app".into());
        let mut review = ProjectReview::new(
            "saved-ssh".into(),
            remote.directory.clone(),
            Arc::downgrade(&remote.logs),
        );
        assert_eq!(review.directory, "~/workspace/my app");
        assert_eq!(review.source, "saved-ssh");
        assert_eq!(review.target, "saved-ssh");
        assert!(review.detecting.is_none());
        assert!(review.last_build.is_none());
        assert!(!Arc::ptr_eq(&review.console.upgrade().unwrap(), &logs));

        drop(remote);
        assert!(!review.render(&Context::default(), &[], &mut DockerPage::default()));
    }
}
