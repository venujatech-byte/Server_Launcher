use super::{
    context_upload::Manifest,
    dockerize::{self, Facts, LockStatus},
    dockerize_templates::{self as templates, Compose, Mode, Recipe},
    page,
};
use crate::config::SshRemoteHost;
use egui::{Color32, Context, RichText, Ui};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
        Arc,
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

pub struct ProjectReview {
    source: String,
    directory: String,
    target: String,
    source_binding: Option<String>,
    target_binding: Option<String>,
    facts: Option<Facts>,
    detecting: Option<ReviewTask<Facts>>,
    uploading: Option<ReviewTask<Manifest>>,
    upload: Option<Manifest>,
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
}

impl ProjectReview {
    pub fn new(source: String, directory: String) -> Self {
        Self {
            target: source.clone(),
            source,
            directory,
            source_binding: None,
            target_binding: None,
            facts: None,
            detecting: None,
            uploading: None,
            upload: None,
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
        }
    }

    pub fn render(&mut self, ctx: &Context, hosts: &[SshRemoteHost]) -> bool {
        self.invalidate_for_host_change(hosts);
        if let Some(result) = self.detecting.as_ref().and_then(ReviewTask::poll) {
            self.detecting = None;
            match result {
                Ok(facts) => {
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
        if let Some(result) = self.uploading.as_ref().and_then(ReviewTask::poll) {
            self.uploading = None;
            match result {
                Ok(upload) => self.upload = Some(upload),
                Err(error) => self.error = Some(error),
            }
        }
        let mut open = true;
        let mut cancel = false;
        let viewport = ctx.screen_rect().size();
        egui::Window::new("Review project for Dockerize")
            .id(egui::Id::new("dockerize-project-review"))
            .open(&mut open)
            .collapsible(false)
            .default_width((viewport.x - 64.0).clamp(260.0, 930.0))
            .max_width((viewport.x - 36.0).max(260.0))
            .frame(card(page::PANEL))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height((viewport.y - 90.0).max(160.0))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(
                                "Confirm the detected setup before creating Docker files.",
                            )
                            .color(page::MUTED),
                        );
                        ui.add_space(8.0);
                        if ui.available_width() >= 745.0 {
                            let available = ui.available_width() - ui.spacing().item_spacing.x;
                            let left = available * 0.64;
                            ui.horizontal_top(|ui| {
                                ui.allocate_ui(egui::vec2(left, 0.0), |ui| self.form(ui, hosts));
                                cancel = ui
                                    .allocate_ui(egui::vec2(available - left, 0.0), |ui| {
                                        self.summary(ui, hosts)
                                    })
                                    .inner;
                            });
                        } else {
                            self.form(ui, hosts);
                            ui.add_space(8.0);
                            cancel = self.summary(ui, hosts);
                        }
                        if let Some(error) = &self.error {
                            ui.colored_label(page::DANGER, error);
                        }
                        self.show_preview(ui, hosts);
                    });
            });
        open && !cancel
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
        self.uploading = None;
        self.upload = None;
        self.error = None;
    }

    fn form(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost]) {
        card(Color32::from_rgb(26, 31, 49)).show(ui, |ui| {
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
                        .hint_text("Absolute project folder")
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
                .spacing([12.0, 7.0])
                .show(ui, |ui| {
                    ui.colored_label(page::MUTED, "Framework");
                    ui.label(self.facts.as_ref().map_or("Awaiting detection", |facts| {
                        facts.framework.unwrap_or("Unrecognized")
                    }));
                    ui.end_row();
                    ui.colored_label(page::MUTED, "Lock file");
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
                    ui.colored_label(page::MUTED, "Node");
                    changed |= ui
                        .add(egui::TextEdit::singleline(&mut self.node).desired_width(95.0))
                        .changed();
                    ui.end_row();
                    if let Some(declared) =
                        self.facts.as_ref().and_then(|facts| facts.node.as_deref())
                    {
                        ui.colored_label(page::MUTED, "engines.node");
                        ui.label(declared);
                        ui.end_row();
                    }
                    if self.production {
                        ui.colored_label(page::MUTED, "Build command");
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
                        ui.colored_label(page::MUTED, "Output folder");
                        changed |= ui
                            .add(egui::TextEdit::singleline(&mut self.output).desired_width(130.0))
                            .changed();
                        ui.end_row();
                    } else {
                        ui.colored_label(page::MUTED, "Vite port");
                        if ui
                            .add(egui::DragValue::new(&mut self.container_port).range(1..=u16::MAX))
                            .changed()
                        {
                            self.startup = dev_command_json(self.container_port);
                            changed = true;
                        }
                        ui.end_row();
                    }
                    ui.colored_label(page::MUTED, "Image tag");
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.image)
                                .desired_width(160.0)
                                .hint_text("my-app:dev"),
                        )
                        .changed();
                    ui.end_row();
                    ui.colored_label(page::MUTED, "Published port");
                    changed |= ui
                        .add(egui::DragValue::new(&mut self.published_port).range(1..=u16::MAX))
                        .changed();
                    ui.end_row();
                });
            if self.production {
                changed |= ui.checkbox(&mut self.spa, "Use SPA fallback").changed();
            } else {
                ui.colored_label(page::MUTED, "Startup command (JSON array)");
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
                    page::WARNING,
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
                ui.colored_label(page::WARNING, templates::INSTALL_WARNING);
            }
            if changed {
                self.clear_preview();
            }
        });
    }

    fn summary(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost]) -> bool {
        card(Color32::from_rgb(29, 33, 51)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.heading("What will happen");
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
                if self.uploading.is_some() {
                    ui.spinner();
                    ui.label("Preparing upload review");
                } else if let Some(upload) = &self.upload {
                    ui.label(format!("{} files · {} bytes to upload · {} entries excluded", upload.files.len(), upload.archive_bytes, upload.excluded));
                }
            }
            let recipe = self.recipe();
            if let Err(reason) = &recipe {
                ui.colored_label(page::WARNING, reason);
            }
            let target = self.target_allowed(hosts);
            if let Err(reason) = &target {
                ui.colored_label(page::WARNING, *reason);
            }
            ui.add_space(10.0);
            if ui.add_enabled(recipe.is_ok(), egui::Button::new("Review Dockerfile")).clicked() {
                self.preview = Some(Preview::Dockerfile);
            }
            if ui.add_enabled(recipe.is_ok() && target.is_ok(), egui::Button::new("Preview build steps")).clicked() {
                self.preview = Some(Preview::Steps);
                if self.needs_upload() && self.upload.is_none() && self.uploading.is_none() {
                    let directory = self.directory.clone();
                    let task = recipe.and_then(|recipe| ReviewTask::start(ui.ctx(), move |cancel| {
                        Manifest::review_recipe(Path::new(&directory), &recipe, cancel)
                    }));
                    match task {
                        Ok(task) => self.uploading = Some(task),
                        Err(error) => self.error = Some(error),
                    }
                }
            }
            ui.colored_label(page::MUTED, "Saving files and building the image are separate steps. Building never starts the app.");
            ui.button("Cancel").clicked()
        }).inner
    }

    fn needs_upload(&self) -> bool {
        self.source == "local" && self.target != "local"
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
            None => dockerize::detect_local(Path::new(&directory)),
        })?);
        Ok(())
    }

    fn show_preview(&self, ui: &mut Ui, hosts: &[SshRemoteHost]) {
        match self.preview {
            Some(Preview::Dockerfile) => {
                if let Ok(recipe) = self.recipe() {
                    ui.heading("Dockerfile");
                    show_code(ui, &recipe.dockerfile);
                    ui.collapsing(".dockerignore", |ui| show_code(ui, &recipe.ignore));
                    if let Some(compose) = &recipe.compose {
                        ui.collapsing("compose.yaml", |ui| show_code(ui, compose));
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
                if let Some(upload) = &self.upload {
                    ui.collapsing(
                        format!("Review {} upload paths", upload.files.len()),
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
                }
                ui.label(format!(
                    "Build and load {} on {}.",
                    self.image,
                    machine_name(&self.target, hosts)
                ));
            }
            None => {}
        }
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
        ui.colored_label(page::MUTED, caption);
        egui::ComboBox::from_id_salt(caption)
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
