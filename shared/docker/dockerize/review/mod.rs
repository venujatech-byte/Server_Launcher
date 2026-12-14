//! Own Dockerize project state and invalidate reviews when the source changes.

mod build;
mod dialog_project;
mod files;
mod form;
mod preview;
mod recipe;
mod summary;
mod ssh_project;
#[cfg(test)]
mod tests;

use super::services::{self, Profile, Setup};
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
    jobs::Job,
    ui_kit::requests::Read as ReviewTask,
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
        Arc, Mutex,
    },
};

fn start_review<T: Send + 'static>(
    ctx: &Context,
    run: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
) -> Result<ReviewTask<T>, String> {
    ReviewTask::launch(ctx, "dockerize-review", run)
        .map_err(|error| format!("Could not start review: {error}"))
}

fn poll_review<T: Send + 'static>(slot: &mut Option<ReviewTask<T>>) -> Option<Result<T, String>> {
    ReviewTask::poll_with(slot, "Dockerize review stopped unexpectedly.")
}

#[derive(Clone, Copy, PartialEq)]
enum Preview {
    Dockerfile,
    Steps,
}

struct BuildPlan {
    service_root: Option<tempfile::TempDir>,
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
    launch: dockerize::Launch,
    profile: Option<Profile>,
    first_open: bool,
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
    custom_base: String,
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
    pub fn for_server(directory: String, console: ServerConsole, command: &str, port: u16) -> Self {
        Self { launch: dockerize::Launch::new(command, port), ..Self::new("local".into(), directory, console) }
    }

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
            launch: dockerize::Launch::default(),
            profile: None,
            first_open: true,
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
            custom_base: String::new(),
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

    pub fn take_handoff_machine(&mut self) -> Option<String> {
        self.handoff_machine.take()
    }

    fn invalidate_for_host_change(&mut self, hosts: &[SshRemoteHost]) {
        let binding = hosts
            .iter()
            .find(|host| host.id == self.source)
            .map(crate::docker::ssh_engine::profile_binding);
        if binding != self.source_binding {
            self.exposed = false;
            self.source_binding = binding;
            self.clear_detection();
        }
        let binding = hosts
            .iter()
            .find(|host| host.id == self.target)
            .map(crate::docker::ssh_engine::profile_binding);
        if binding != self.target_binding {
            self.exposed = false;
            self.target_binding = binding;
            self.clear_preview();
        }
    }

    fn clear_detection(&mut self) {
        self.detecting = None;
        self.facts = None;
        self.profile = None;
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
