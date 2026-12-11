//! Build state and job submission shared by Builds and Dockerize.

mod details;
mod editor;
mod tab_context;
mod tab_dockerfile;
mod tab_log;
mod history;
mod progress;
mod runner;
mod spec;
#[cfg(test)]
mod tests;

use super::{
    image_actions::valid_reference,
    jobs::{Job, JobEngine, JobQueue, JobState},
    page, DockerCommand, Engine,
};
use egui::{RichText, Ui};
use serde_json::Value;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

const PREVIEW_LIMIT: u64 = 64 * 1024;
const LOG_LIMIT: u64 = 256 * 1024;
const CAPTURE_LIMIT: u64 = 32 * 1024 * 1024;

pub(super) struct BuildxFeatures {
    check: bool,
    progress: &'static str,
}

#[derive(Clone)]
struct BuildSpec {
    directory: String,
    dockerfile: String,
    tag: String,
    pull: bool,
    no_cache: bool,
    secret_id: String,
    secret_file: String,
    upload: bool,
}

#[derive(Default)]
pub(super) struct Progress {
    pub(super) summary: Option<String>,
    pub(super) job_output: Option<Arc<str>>,
    show_job_output: bool,
    log: String,
    dockerfile: String,
    image_id: Option<String>,
    console: Option<(ServerConsole, String)>,
}

pub type ServerConsole =
    std::sync::Weak<Mutex<std::collections::VecDeque<crate::service::LogEntry>>>;

#[derive(Clone)]
pub(super) enum ReviewedContext {
    Snapshot(Arc<super::context_upload::Manifest>),
    SshFolder(super::dockerize_templates::Recipe),
}

impl Progress {
    pub(super) fn image_id(&self) -> Option<String> {
        self.image_id.clone()
    }

    pub(super) fn mirror(&self, text: &str) {
        if let Some((owner, target)) = &self.console {
            let Some(console) = owner.upgrade() else {
                return;
            };
            crate::service::push_log_line(
                &format!("[Dockerize · {target}] {text}"),
                &console,
                2000,
                crate::service::LogKind::Launcher,
            );
        }
    }
}

pub struct Request {
    engine: Engine,
    spec: BuildSpec,
    progress: Arc<Mutex<Progress>>,
    check: bool,
    upload: Option<Arc<super::context_upload::Manifest>>,
    recipe: Option<super::dockerize_templates::Recipe>,
}

#[derive(Default, Eq, PartialEq)]
enum Tab {
    Dockerfile,
    Context,
    #[default]
    Log,
}

struct EditorTask<T> {
    receive: std::sync::mpsc::Receiver<Result<T, String>>,
    cancel: Arc<AtomicBool>,
}

impl<T> Drop for EditorTask<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

struct Record {
    spec: BuildSpec,
    engine_name: String,
    job: Job,
    progress: Arc<Mutex<Progress>>,
    check: bool,
    upload: Option<(usize, u64)>,
}

#[derive(Default)]
pub struct Builds {
    pub open: bool,
    draft: BuildSpec,
    history: Vec<Record>,
    selected: Option<usize>,
    filter: Option<JobState>,
    tab: Tab,
    error: Option<String>,
    manifest: Option<Arc<super::context_upload::Manifest>>,
    preparing: Option<EditorTask<super::context_upload::Manifest>>,
    buildx: Option<Result<BuildxFeatures, String>>,
    pending_buildx: Option<EditorTask<BuildxFeatures>>,
}

impl Builds {
    pub(super) fn can_rebuild(&self, id: u64, target: &super::jobs::JobTarget) -> bool {
        self.rebuild_spec(id, target).is_some()
    }

    pub(super) fn open_rebuild(&mut self, id: u64, target: &super::jobs::JobTarget) -> bool {
        let Some(spec) = self.rebuild_spec(id, target).cloned() else { return false };
        self.reset_editor();
        self.draft = spec;
        self.open = true;
        true
    }

    fn rebuild_spec(&self, id: u64, target: &super::jobs::JobTarget) -> Option<&BuildSpec> {
        self.history.iter().find_map(|record| {
            let snapshot = record.job.snapshot();
            (snapshot.id == id && snapshot.target == *target && !record.check
                && matches!(snapshot.state, JobState::Succeeded | JobState::Failed | JobState::Canceled))
                .then_some(&record.spec)
        })
    }

    pub(super) fn open_existing(&mut self, directory: String, tag: String, upload: bool) {
        self.reset_editor();
        self.draft.directory = directory;
        self.draft.tag = tag;
        self.draft.upload = upload;
        self.open = true;
    }

    pub fn count(&self, engine: &Engine) -> usize {
        self.count_for(&engine.job_target())
    }

    fn count_for(&self, target: &super::jobs::JobTarget) -> usize {
        self.history
            .iter()
            .filter(|record| record.job.snapshot().target == *target)
            .count()
    }

    pub fn reset_editor(&mut self) {
        self.open = false;
        self.draft = BuildSpec::default();
        self.error = None;
        self.manifest = None;
        self.preparing = None;
        self.buildx = None;
        self.pending_buildx = None;
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        stale: bool,
        tabs: Option<egui::Rect>,
    ) {
        if self.open {
            self.editor(ui, engine, engine_name, queue, stale);
        }
        let target = engine.job_target();
        if self
            .selected
            .is_some_and(|index| self.history[index].job.snapshot().target != target)
        {
            self.selected = None;
        }
        page::resource_panes(ui, tabs, |ui, pane| match pane {
            page::Pane::List => self.history_panel(ui, &target),
            page::Pane::Detail => {
                if self.selected.is_some() {
                    self.build_details(ui);
                } else {
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.colored_label(page::theme(ui).text_muted, "Select a build to see its details.");
                    });
                }
            }
        });
    }

    pub(super) fn submit_dockerize(
        &mut self,
        queue: &mut JobQueue,
        engine: Engine,
        directory: String,
        tag: String,
        context: ReviewedContext,
        console: ServerConsole,
    ) -> Result<Job, String> {
        let (upload, recipe) = match context {
            ReviewedContext::Snapshot(manifest) => (Some(manifest), None),
            ReviewedContext::SshFolder(recipe) => (None, Some(recipe)),
        };
        let engine_name = engine.job_target().label();
        let spec = BuildSpec {
            upload: upload.is_some() && matches!(engine, Engine::Remote(_)),
            directory,
            tag,
            ..Default::default()
        };
        let progress = Progress {
            show_job_output: true,
            console: Some((console, engine_name.clone())),
            ..Default::default()
        };
        let job = self.enqueue(
            &engine_name,
            queue,
            Request {
                engine,
                spec,
                progress: Arc::new(Mutex::new(progress)),
                check: false,
                upload,
                recipe,
            },
        )?;
        Ok(job)
    }

    fn enqueue(
        &mut self,
        engine_name: &str,
        queue: &mut JobQueue,
        request: Request,
    ) -> Result<Job, String> {
        request.spec.validate(&request.engine)?;
        let Request {
            engine,
            spec,
            progress,
            check,
            upload,
            ..
        } = &request;
        let totals = upload
            .as_ref()
            .map(|manifest| (manifest.files.len(), manifest.bytes));
        let engine = engine.clone();
        let adapter = match &engine {
            Engine::Local(target) => JobEngine::Local(target),
            Engine::Remote(engine) => JobEngine::Ssh(engine),
        };
        let (spec, progress, check) = (spec.clone(), progress.clone(), *check);
        let job = queue
            .submit_build(adapter, request, check)
            .map_err(|error| error.to_string())?;
        self.selected = Some(self.history.len());
        self.history.push(Record {
            spec,
            engine_name: engine_name.into(),
            job: job.clone(),
            progress,
            check,
            upload: totals,
        });
        self.tab = Tab::Log;
        Ok(job)
    }
}

pub(super) fn state(state: JobState) -> &'static str {
    match state {
        JobState::Queued => "Queued",
        JobState::Running => "Running",
        JobState::Succeeded => "Succeeded",
        JobState::Failed => "Failed",
        JobState::Canceled => "Canceled",
        JobState::Unknown => "Interrupted · outcome unknown",
    }
}
