use super::{
    containers::{poll, spawn},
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

impl BuildxFeatures {
    pub(super) fn probe(engine: &Engine) -> Result<Self, String> {
        engine
            .read("buildx", &["build", "--help"])
            .ok()
            .and_then(|help| Self::from_help(&help))
            .ok_or_else(|| {
                "Buildx is unavailable on this machine. Install the Docker Buildx plugin.".into()
            })
    }

    fn from_help(help: &str) -> Option<Self> {
        let usage = help.trim_start().strip_prefix("Usage:")?;
        if !usage.split_whitespace().take(3).eq(["docker", "buildx", "build"]) {
            return None;
        }
        Some(Self {
            check: help.split_whitespace().any(|option| option == "--check"),
            progress: if help.contains("rawjson") {
                "rawjson"
            } else {
                "plain"
            },
        })
    }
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

impl Default for BuildSpec {
    fn default() -> Self {
        Self {
            directory: String::new(),
            dockerfile: "Dockerfile".into(),
            tag: String::new(),
            pull: false,
            no_cache: false,
            secret_id: String::new(),
            secret_file: String::new(),
            upload: false,
        }
    }
}

impl BuildSpec {
    fn resolved_dockerfile(&self, engine: &Engine) -> Option<String> {
        let windows_paths = cfg!(windows) && (self.upload || matches!(engine, Engine::Local(_)));
        normalize_dockerfile(&self.dockerfile, windows_paths)
    }

    fn validate(&self, engine: &Engine) -> Result<(), String> {
        let directory = self.directory.trim();
        let dockerfile = self.dockerfile.trim();
        let absolute = match engine {
            Engine::Local(_) => Path::new(directory).is_absolute(),
            Engine::Remote(_) if self.upload => Path::new(directory).is_absolute(),
            Engine::Remote(_) => directory.starts_with('/'),
        };
        if !absolute || directory.chars().any(char::is_control) {
            return Err("Enter an absolute project folder on the selected machine.".into());
        }
        if !valid_dockerfile(dockerfile) {
            return Err("Enter a Dockerfile path relative to the project folder.".into());
        }
        if !valid_reference(self.tag.trim()) || self.tag.contains('@') {
            return Err("Enter an image tag such as my-app:dev.".into());
        }
        if !self.secret_id.trim().is_empty() || !self.secret_file.trim().is_empty() {
            let id = self.secret_id.trim();
            let file = self.secret_file.trim();
            let absolute = match engine {
                Engine::Local(_) => Path::new(file).is_absolute(),
                Engine::Remote(_) => file.starts_with('/'),
            };
            if id.is_empty()
                || !id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
                || !absolute
                || file.contains([',', '"'])
                || file.chars().any(char::is_control)
            {
                return Err(
                    "Enter a BuildKit secret ID and an absolute file path on the build machine."
                        .into(),
                );
            }
        }
        Ok(())
    }

    fn command(&self, engine: &Engine, progress: &str, check: bool) -> DockerCommand {
        self.command_base(engine, progress, check)
            .args(["--file", self.dockerfile.trim()])
    }

    fn command_base(&self, engine: &Engine, progress: &str, check: bool) -> DockerCommand {
        let mut command = DockerCommand::new(engine.target(), "buildx").args([
            "build",
            "--builder",
            "default",
            "--progress",
            progress,
            "--tag",
            self.tag.trim(),
        ]);
        if self.pull {
            command = command.arg("--pull");
        }
        if self.no_cache {
            command = command.arg("--no-cache");
        }
        if !self.secret_file.trim().is_empty() {
            command = command.arg("--secret").arg(format!(
                "id={},src={}",
                self.secret_id.trim(),
                self.secret_file.trim()
            ));
        }
        command.arg(if check { "--check" } else { "--load" })
    }
}

fn valid_dockerfile(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('-')
        && !path.contains(['\\', ':'])
        && !path.chars().any(char::is_control)
        && Path::new(path)
            .components()
            .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
        && Path::new(path).file_name().is_some()
}

fn normalize_dockerfile(path: &str, windows_paths: bool) -> Option<String> {
    let path = path.trim();
    let path = if windows_paths {
        std::borrow::Cow::Owned(path.replace('\\', "/"))
    } else {
        std::borrow::Cow::Borrowed(path)
    };
    if !valid_dockerfile(&path) {
        return None;
    }
    let normalized = Path::new(path.as_ref())
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/");
    valid_dockerfile(&normalized).then_some(normalized)
}

#[derive(Default)]
pub(super) struct Progress {
    pub(super) summary: Option<String>,
    pub(super) job_output: Option<Arc<str>>,
    show_job_output: bool,
    log: String,
    dockerfile: String,
    image_id: Option<String>,
    console: Option<(ServerConsole, egui::Context, String)>,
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
        if let Some((owner, ctx, target)) = &self.console {
            let Some(console) = owner.upgrade() else {
                return;
            };
            crate::service::push_log_line(
                &format!("[Dockerize · {target}] {text}"),
                &console,
                2000,
                crate::service::LogKind::Launcher,
            );
            ctx.request_repaint();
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

impl Request {
    pub(super) fn job_progress(&self) -> Arc<Mutex<Progress>> {
        Arc::clone(&self.progress)
    }

    pub(super) fn job_details(&self) -> super::jobs::JobDetails {
        let tag = self.spec.tag.trim();
        let title = if self.check {
            "Check Dockerfile"
        } else {
            "Build image"
        };
        super::jobs::JobDetails::new(
            format!("{title} · {tag}"),
            if self.check {
                super::jobs::Probe::Engine
            } else {
                super::jobs::Probe::Image(tag.into())
            },
        )
    }

    pub fn run(self, job: &Job, timeout: Duration) -> io::Result<Output> {
        self.spec.validate(&self.engine).map_err(invalid)?;
        let features = BuildxFeatures::probe(&self.engine).map_err(invalid)?;
        if self.check && !features.check {
            return Err(invalid(
                "This Buildx version does not support Dockerfile checks.",
            ));
        }
        match &self.engine {
            Engine::Local(_) => self.local(features.progress, job, timeout),
            Engine::Remote(engine) => self.remote(engine, features.progress, job, timeout),
        }
    }

    fn local(&self, format: &str, job: &Job, timeout: Duration) -> io::Result<Output> {
        let (preview, root, input) = if let Some(manifest) = &self.upload {
            (manifest.preview.clone(), None, Some(manifest.open()?))
        } else {
            let root = Path::new(self.spec.directory.trim()).canonicalize()?;
            let dockerfile = root.join(self.spec.dockerfile.trim()).canonicalize()?;
            if !root.is_dir() || !dockerfile.starts_with(&root) || !dockerfile.is_file() {
                return Err(invalid(
                    "The Dockerfile must be a regular file inside the selected build context.",
                ));
            }
            (
                read_preview(File::open(&dockerfile)?, PREVIEW_LIMIT)?,
                Some(root),
                None,
            )
        };
        self.progress.lock().unwrap().dockerfile = preview;
        let stage = tempfile::tempdir()?;
        let iid = stage.path().join("iid");
        let metadata = stage.path().join("metadata.json");
        let mut docker = self.spec.command(&self.engine, format, self.check);
        if !self.check {
            docker = docker.args([
                "--iidfile",
                path_str(&iid)?,
                "--metadata-file",
                path_str(&metadata)?,
            ]);
        }
        let mut command = self
            .engine
            .command(docker.args(["--", if input.is_some() { "-" } else { "." }]));
        if let Some(root) = root {
            command.current_dir(root);
        }
        command
            .env_remove("BUILDX_BUILDER")
            .env_remove("DOCKER_DEFAULT_PLATFORM");
        let output = run_progress(command, input, false, &self.progress, job, timeout)?;
        if output.status.success() && !self.check {
            let iid = read_preview(File::open(iid)?, 256)?;
            let metadata = read_preview(File::open(metadata)?, PREVIEW_LIMIT)?;
            self.verify_image(iid.trim(), &metadata, job.cancel_flag())?;
        }
        Ok(output)
    }

    fn remote(
        &self,
        ssh: &super::SshEngine,
        format: &str,
        job: &Job,
        timeout: Duration,
    ) -> io::Result<Output> {
        let (setup, input) = if let Some(upload) = &self.upload {
            self.progress.lock().unwrap().dockerfile = upload.preview.clone();
            (
                super::context_upload::remote_prefix(&upload.digest),
                Some(upload.open()?),
            )
        } else if let Some(recipe) = &self.recipe {
            self.progress.lock().unwrap().dockerfile = recipe.dockerfile.clone();
            (
                remote_recipe_setup(self.spec.directory.trim(), recipe),
                None,
            )
        } else {
            let directory = super::quote_posix(self.spec.directory.trim());
            let file = super::quote_posix(self.spec.dockerfile.trim());
            let preview =
                format!("cd -- {directory} && test -f {file} && head -c {PREVIEW_LIMIT} -- {file}");
            let command = crate::remote::build_docker_binary_ssh_command(&ssh.host, &preview);
            let file_output = crate::remote::docker_process_output(
                command,
                Duration::from_secs(15),
                Some(job.cancel_flag()),
                None,
            )?;
            if !file_output.status.success() {
                return Err(invalid(
                    "Could not read the Dockerfile on the selected SSH machine.",
                ));
            }
            self.progress.lock().unwrap().dockerfile =
                String::from_utf8_lossy(&file_output.stdout).into_owned();
            let mut setup = format!("cd -- {directory} || exit 1\n");
            if !self.check {
                setup.push_str(
                    r#"umask 077
stage=$(mktemp -d "${TMPDIR:-/tmp}/server-launcher-build.XXXXXXXX") || exit 1
trap 'rm -f -- "$stage/iid" "$stage/metadata.json"; rmdir -- "$stage"' 0
trap 'exit 125' HUP INT TERM
"#,
                );
            }
            (setup, None)
        };
        let docker = if self.recipe.is_some() {
            format!(
                "{} --file \"$stage/Dockerfile\"",
                self.spec
                    .command_base(&self.engine, format, self.check)
                    .to_posix_shell()
            )
        } else {
            self.spec
                .command(&self.engine, format, self.check)
                .to_posix_shell()
        };
        let action = if self.check {
            format!("{docker} -- . >&2")
        } else {
            format!(
                r#"{docker} --iidfile "$stage/iid" --metadata-file "$stage/metadata.json" -- . >&2 || exit "$?"
cat -- "$stage/iid" || exit 1
printf '\n'
cat -- "$stage/metadata.json"
"#
            )
        };
        let script = format!(
            "unset {} BUILDX_BUILDER DOCKER_DEFAULT_PLATFORM\n{setup}{action}",
            super::CLEARED_DOCKER_ENV.join(" "),
        );
        let output = run_progress(
            super::remote_binary_command(ssh, &script),
            input,
            true,
            &self.progress,
            job,
            timeout,
        )?;
        if output.status.success() && !self.check {
            let result = std::str::from_utf8(&output.stdout)
                .map_err(|_| invalid("Buildx returned unreadable image metadata."))?;
            let (iid, metadata) = result
                .split_once('\n')
                .ok_or_else(|| invalid("Buildx did not report the image ID and metadata."))?;
            self.verify_image(iid.trim(), metadata, job.cancel_flag())?;
        }
        Ok(Output {
            stdout: Vec::new(),
            ..output
        })
    }

    fn verify_image(&self, iid: &str, metadata: &str, cancel: &AtomicBool) -> io::Result<()> {
        if cancel.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let metadata: Value = serde_json::from_str(metadata)
            .map_err(|_| invalid("Buildx did not write valid image metadata."))?;
        let expected = metadata["containerimage.config.digest"]
            .as_str()
            .unwrap_or(iid);
        super::images::validate_id(expected).map_err(invalid)?;
        let image = super::images::inspect_image(&self.engine, self.spec.tag.trim())
            .map_err(|_| invalid("The build finished, but its image could not be verified on the selected engine."))?;
        if image["Id"].as_str() != Some(expected) {
            return Err(invalid("The build finished, but the tag does not match its image ID on the selected engine."));
        }
        self.progress.lock().unwrap().image_id = Some(expected.into());
        Ok(())
    }
}

fn remote_recipe_setup(directory: &str, recipe: &super::dockerize_templates::Recipe) -> String {
    use super::quote_posix;
    format!(
        r#"project={}
[ ! -L "$project" ] && cd -P -- "$project" || exit 1
case "$(pwd -P)" in /|/tmp) exit 1;; esac
umask 077
stage=$(mktemp -d /tmp/server-launcher-recipe.XXXXXXXX) || exit 1
trap 'rm -f -- "$stage/Dockerfile" "$stage/Dockerfile.dockerignore" "$stage/iid" "$stage/metadata.json"; rmdir -- "$stage"' 0
trap 'exit 125' HUP INT TERM
printf '%s' {} > "$stage/Dockerfile" || exit 1
ignore=.dockerignore
if [ -e Dockerfile.dockerignore ] || [ -L Dockerfile.dockerignore ]; then ignore=Dockerfile.dockerignore; fi
if [ -L "$ignore" ]; then exit 1; fi
if [ -e "$ignore" ]; then
    [ -f "$ignore" ] && [ "$(stat -c '%s' -- "$ignore")" -le 65536 ] || exit 1
    head -c 65536 -- "$ignore" > "$stage/Dockerfile.dockerignore" || exit 1
fi
printf '\n%s\n%s\n' {} 'Dockerfile
Dockerfile.dockerignore
.dockerignore' >> "$stage/Dockerfile.dockerignore" || exit 1
"#,
        quote_posix(directory),
        quote_posix(&recipe.dockerfile),
        quote_posix(&recipe.ignore)
    )
}

fn path_str(path: &Path) -> io::Result<&str> {
    path.to_str()
        .ok_or_else(|| invalid("Build metadata path cannot be represented as text."))
}

fn invalid(error: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, error.into())
}

fn read_preview(file: File, limit: u64) -> io::Result<String> {
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn run_progress(
    mut command: Command,
    input: Option<File>,
    structured_stdout: bool,
    progress: &Arc<Mutex<Progress>>,
    job: &Job,
    timeout: Duration,
) -> io::Result<Output> {
    let capture = tempfile::NamedTempFile::new()?;
    let mut progress_reader = capture.reopen()?;
    let result = tempfile::tempfile()?;
    command
        .stdin(input.map_or_else(Stdio::null, Stdio::from))
        .stdout(Stdio::from(if structured_stdout {
            result.try_clone()?
        } else {
            capture.as_file().try_clone()?
        }))
        .stderr(Stdio::from(capture.as_file().try_clone()?));
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = job.spawn_engine(&mut command)?;
    drop(command);
    let start = Instant::now();
    let mut seen = 0;
    let status = loop {
        let length = capture
            .as_file()
            .metadata()
            .map(|info| info.len())
            .unwrap_or(seen);
        if length > CAPTURE_LIMIT
            || result
                .metadata()
                .is_ok_and(|info| info.len() > PREVIEW_LIMIT)
        {
            super::stop_stream(&mut child);
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        if length != seen {
            // Read from a separate file position from the child writer.
            let read = (|| {
                progress_reader.seek(SeekFrom::Start(length.saturating_sub(LOG_LIMIT)))?;
                let mut bytes = Vec::new();
                (&mut progress_reader)
                    .take(LOG_LIMIT)
                    .read_to_end(&mut bytes)?;
                Ok::<_, io::Error>(bytes)
            })();
            match read {
                Ok(bytes) => update_progress(progress, &String::from_utf8_lossy(&bytes)),
                Err(error) => {
                    super::stop_stream(&mut child);
                    return Err(error);
                }
            }
            seen = length;
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if !job.cancel_requested() && start.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(250));
            }
            result => {
                super::stop_stream(&mut child);
                return Err(result
                    .err()
                    .unwrap_or_else(|| io::ErrorKind::TimedOut.into()));
            }
        }
    };
    let final_length = capture.as_file().metadata()?.len();
    if final_length > CAPTURE_LIMIT || result.metadata()?.len() > PREVIEW_LIMIT {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    if final_length != seen {
        progress_reader.seek(SeekFrom::Start(final_length.saturating_sub(LOG_LIMIT)))?;
        let text = read_preview(progress_reader, LOG_LIMIT)?;
        update_progress(progress, &text);
    }
    let mut result = result;
    result.rewind()?;
    let mut stdout = Vec::new();
    result.take(PREVIEW_LIMIT).read_to_end(&mut stdout)?;
    Ok(Output {
        status,
        stdout,
        stderr: Vec::new(),
    })
}

fn update_progress(progress: &Arc<Mutex<Progress>>, text: &str) {
    let mut progress = progress.lock().unwrap();
    if progress.show_job_output {
        progress.log = super::jobs::redact(summarize(text).as_bytes(), &[]);
        progress.job_output = Some(progress.log.as_str().into());
    }
    let mut steps = std::collections::HashMap::<String, bool>::new();
    for line in text.lines() {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        for vertex in record["vertexes"].as_array().into_iter().flatten() {
            let Some(id) = vertex["digest"].as_str() else {
                continue;
            };
            let complete =
                !vertex["completed"].is_null() || vertex["cached"].as_bool() == Some(true);
            steps
                .entry(id.to_owned())
                .and_modify(|prior| *prior |= complete)
                .or_insert(complete);
        }
    }
    if !steps.is_empty() {
        let complete = steps.values().filter(|complete| **complete).count();
        let summary = format!(
            "{complete} of {} reported build steps completed",
            steps.len()
        );
        if progress.summary.as_deref() != Some(&summary) {
            progress.mirror(&summary);
            progress.summary = Some(summary);
        }
    } else if let Some(last) = progress
        .job_output
        .as_deref()
        .and_then(|log| {
            log.lines()
                .rfind(|line| !line.trim().is_empty() && *line != "[redacted]")
        })
    {
        let last: String = last.chars().take(240).collect();
        if progress.summary.as_ref() != Some(&last) {
            progress.mirror(&last);
            progress.summary = Some(last);
        }
    }
}

fn summarize(raw: &str) -> String {
    use base64::Engine as _;
    let mut out = String::new();
    for line in raw.lines() {
        if let Ok(value) = serde_json::from_str::<Value>(line) {
            let mut handled = false;
            if let Some(vertices) = value["vertexes"].as_array() {
                handled = true;
                for vertex in vertices {
                    if let Some(name) = vertex["name"].as_str() {
                        let status = if vertex.get("error").is_some() {
                            "Failed"
                        } else if vertex["cached"].as_bool() == Some(true) {
                            "Cached"
                        } else if !vertex["completed"].is_null() {
                            "Done"
                        } else {
                            "Running"
                        };
                        append_text(&mut out, &format!("{status} · {name}"));
                        if let Some(error) = vertex["error"].as_str() {
                            append_text(&mut out, error);
                        }
                    }
                }
            }
            if let Some(logs) = value["logs"].as_array() {
                handled = true;
                for log in logs {
                    if let Some(encoded) = log.get("data").and_then(Value::as_str) {
                        if let Ok(decoded) =
                            base64::engine::general_purpose::STANDARD.decode(encoded)
                        {
                            append_text(&mut out, &String::from_utf8_lossy(&decoded));
                        }
                    }
                }
            }
            if handled || value["statuses"].is_array() {
                continue;
            }
        }
        append_text(&mut out, line);
    }
    out
}

fn append_text(out: &mut String, value: &str) {
    out.extend(
        value
            .chars()
            .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t')),
    );
    if !out.ends_with('\n') {
        out.push('\n');
    }
}

#[derive(Default, Eq, PartialEq)]
enum Tab {
    Dockerfile,
    Context,
    #[default]
    Log,
}

struct UploadReview {
    receive: std::sync::mpsc::Receiver<Result<super::context_upload::Manifest, String>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for UploadReview {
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
    preparing: Option<UploadReview>,
    buildx: Option<Result<BuildxFeatures, String>>,
    pending_buildx: Option<std::sync::mpsc::Receiver<Result<BuildxFeatures, String>>>,
}

impl Builds {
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
        page::resource_panes(ui, |ui, pane| match pane {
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

    fn history_panel(&mut self, ui: &mut Ui, target: &super::jobs::JobTarget) {
        let p = page::theme(ui);
        egui::Frame::none().inner_margin(12.0).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Build history");
                for (state, label) in [
                    (None, "All"),
                    (Some(JobState::Succeeded), "Succeeded"),
                    (Some(JobState::Failed), "Failed"),
                    (Some(JobState::Running), "Running"),
                ] {
                    page::filter(ui, &mut self.filter, state, label);
                }
            });
            let columns = [
                (0.30, "PROJECT"),
                (0.28, "TAG"),
                (0.24, "STATUS"),
                (0.12, "WHEN"),
            ];
            let width = (ui.available_width() - 26.0).max(0.0);
            page::table_header(ui, &columns.map(|(fraction, heading)| (heading, width * fraction)));
            egui::ScrollArea::vertical()
                .id_salt("docker-build-history")
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    let mut displayed = false;
                    for (index, record) in self.history.iter().enumerate().rev() {
                        let job = record.job.snapshot();
                        if job.target != *target {
                            continue;
                        }
                        if self.filter.is_some_and(|state| job.state != state) {
                            continue;
                        }
                        displayed = true;
                        let project = Path::new(&record.spec.directory)
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or(&record.spec.directory);
                        let queued: chrono::DateTime<chrono::Local> = job.queued_at.into();
                        let active = self.selected == Some(index);
                        let fill = if active {
                            p.bg_card_active
                        } else if index % 2 == 0 {
                            p.bg_subtle
                        } else {
                            p.bg_card
                        };
                        egui::Frame::none()
                            .fill(fill)
                            .rounding(6.0)
                            .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let label = egui::Label::new(RichText::new(project).strong())
                                        .truncate()
                                        .halign(egui::Align::Min)
                                        .sense(egui::Sense::click());
                                    if page::table_label(ui, width * columns[0].0, label)
                                        .on_hover_text(project)
                                        .clicked()
                                    {
                                        self.selected = Some(index);
                                    }
                                    super::containers::cell(
                                        ui,
                                        &record.spec.tag,
                                        width * columns[1].0,
                                        p.text_primary,
                                    );
                                    let color = match job.state {
                                        JobState::Succeeded => p.success,
                                        JobState::Running => p.info,
                                        JobState::Failed => p.danger,
                                        JobState::Unknown => p.warning,
                                        _ => p.text_muted,
                                    };
                                    let status = if record.check {
                                        format!("Check · {}", state(job.state))
                                    } else {
                                        state(job.state).into()
                                    };
                                    super::containers::cell(
                                        ui,
                                        &status,
                                        width * columns[2].0,
                                        color,
                                    );
                                    super::containers::cell(
                                        ui,
                                        &queued.format("%H:%M").to_string(),
                                        width * columns[3].0,
                                        p.text_muted,
                                    );
                                });
                            });
                        if matches!(job.state, JobState::Queued | JobState::Running) {
                            ui.ctx().request_repaint_after(Duration::from_millis(250));
                        }
                    }
                    if !displayed {
                        let message = if self.count_for(target) == 0 {
                            "No builds on this engine yet."
                        } else {
                            "No builds match this filter."
                        };
                        ui.colored_label(p.text_muted, message);
                    }
                });
        });
    }

    fn build_details(&mut self, ui: &mut Ui) {
        let Some(index) = self.selected else { return };
        let record = &self.history[index];
        let job = record.job.snapshot();
        egui::Frame::none().fill(page::theme(ui).bg_card).rounding(12.0).inner_margin(12.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(&record.spec.tag).text_style(egui::TextStyle::Heading).strong().color(page::theme(ui).text_primary));
            ui.label(RichText::new(&record.engine_name).small().color(page::theme(ui).text_muted));
            ui.columns(2, |columns| {
                page::tile(&mut columns[0], "Project folder", &record.spec.directory);
                page::tile(&mut columns[1], "Image tag", &record.spec.tag);
            });
            if matches!(job.state, JobState::Queued | JobState::Running) && ui.button("Cancel build").clicked() {
                record.job.cancel();
            }
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Dockerfile, "Dockerfile");
                ui.selectable_value(&mut self.tab, Tab::Context, "Context");
                ui.selectable_value(&mut self.tab, Tab::Log, "Build log");
            });
            let progress = record.progress.lock().unwrap();
            if let Some(id) = &progress.image_id { ui.label(format!("Verified image: {id}")); }
            egui::ScrollArea::vertical().id_salt("docker-build-details")
                .max_height(ui.available_height())
                .stick_to_bottom(self.tab == Tab::Log).show(ui, |ui| {
                    if !job.output.trim().is_empty() { ui.label(job.output.trim()); }
                    match self.tab {
                    Tab::Dockerfile => { page::code(ui, if progress.dockerfile.is_empty() { "Preview unavailable." } else { &progress.dockerfile }); }
                    Tab::Context => {
                        ui.label(format!("Project folder: {}", record.spec.directory));
                        ui.label(format!("Dockerfile: {}", record.spec.dockerfile));
                        if let Some((count, bytes)) = record.upload {
                            ui.label(format!("Reviewed local snapshot: {count} files · {bytes} bytes"));
                        }
                        ui.label("Docker applies the project’s .dockerignore when reading the context.");
                    }
                    Tab::Log => { page::code(ui, if !progress.show_job_output {
                        "Build output is hidden for builds that use a secret file."
                    } else if progress.log.is_empty() {
                        "No build output yet."
                    } else {
                        &progress.log
                    }); }
                    }
                });
        });
    }

    fn editor(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        stale: bool,
    ) {
        if let Some(result) = poll(&mut self.pending_buildx) {
            self.buildx = Some(result);
        }
        if !stale && self.buildx.is_none() && self.pending_buildx.is_none() {
            self.pending_buildx = Some(spawn(ui, engine, |engine| BuildxFeatures::probe(&engine)));
        }
        if let Some(pending) = &self.preparing {
            let result = match pending.receive.try_recv() {
                Ok(result) => Some(result),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Some(Err("The upload review stopped unexpectedly.".into()))
                }
            };
            if let Some(result) = result {
                self.preparing = None;
                match result {
                    Ok(manifest) => self.manifest = Some(Arc::new(manifest)),
                    Err(error) => self.error = Some(error),
                }
            }
        }
        let mut close = false;
        page::dialog(ui.ctx(), "docker-build-editor", "New Build")
            .vscroll(true)
            .show(ui.ctx(), |ui| {
                page::dialog_style(ui);
                ui.label(engine_name);
                let remote = matches!(engine, Engine::Remote(_));
                if remote {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .selectable_value(&mut self.draft.upload, false, "SSH project folder")
                            .changed()
                            || ui
                                .selectable_value(
                                    &mut self.draft.upload,
                                    true,
                                    "Upload from This PC",
                                )
                                .changed()
                        {
                            self.manifest = None;
                            self.preparing = None;
                            self.draft.directory.clear();
                        }
                    });
                }
                ui.label(if remote && !self.draft.upload {
                    "Project folder on the SSH machine"
                } else {
                    "Project folder on This PC"
                });
                let changed = ui
                    .add(egui::TextEdit::singleline(&mut self.draft.directory).desired_width(360.0))
                    .changed();
                ui.label("Dockerfile relative to the project folder");
                if ui
                    .text_edit_singleline(&mut self.draft.dockerfile)
                    .changed()
                    || changed
                {
                    self.manifest = None;
                    self.preparing = None;
                }
                if self.draft.upload {
                    if self.preparing.is_some() {
                        ui.spinner();
                        ui.label("Preparing an upload snapshot locally.");
                    } else if ui.button("Review Upload").clicked() {
                        self.error = self.prepare_upload(ui, engine).err();
                    }
                    if let Some(manifest) = &self.manifest {
                        ui.label(format!(
                            "Upload: {} files · {} bytes · {} entries excluded",
                            manifest.files.len(),
                            manifest.bytes,
                            manifest.excluded
                        ));
                        ui.label("Review every included path. Only this snapshot will be sent.");
                        egui::ScrollArea::vertical()
                            .id_salt("docker-upload-manifest")
                            .max_height(145.0)
                            .show_rows(ui, 16.0, manifest.files.len(), |ui, rows| {
                                for path in &manifest.files[rows] {
                                    ui.monospace(path);
                                }
                            });
                    }
                }
                ui.label("Image tag");
                ui.add(egui::TextEdit::singleline(&mut self.draft.tag).hint_text("my-app:dev"));
                ui.checkbox(&mut self.draft.pull, "Pull updated base images");
                ui.checkbox(&mut self.draft.no_cache, "Ignore the build cache");
                ui.collapsing("BuildKit secret", |ui| {
                    ui.label("The build reads this file on the selected engine’s machine.");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.draft.secret_id)
                            .hint_text("Secret ID"),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.draft.secret_file)
                            .hint_text("Absolute secret file path"),
                    );
                });
                if stale {
                    ui.colored_label(page::theme(ui).warning, "Wait for the engine connection.");
                }
                if let Some(error) = &self.error {
                    ui.colored_label(page::theme(ui).danger, error);
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                    if let Some(Err(error)) = &self.buildx {
                        ui.colored_label(page::theme(ui).warning, error);
                    } else if self.pending_buildx.is_some() {
                        ui.spinner();
                        ui.label("Checking Buildx support.");
                    }
                    for (caption, check) in [("Check Dockerfile", true), ("Build Image", false)] {
                        let blocked = match &self.buildx {
                            _ if stale => Some("Wait for the engine connection."),
                            Some(Err(error)) => Some(error.as_str()),
                            None => Some("Wait for the Buildx capability check."),
                            Some(Ok(features)) if check && !features.check => {
                                Some("This Buildx version does not support Dockerfile checks.")
                            }
                            Some(Ok(_)) if self.draft.upload && self.manifest.is_none() => {
                                Some("Review the upload before starting the build.")
                            }
                            _ => None,
                        };
                        if ui
                            .add_enabled(blocked.is_none(), if check {
                                egui::Button::new(caption)
                            } else {
                                page::primary(ui, caption)
                            })
                            .on_disabled_hover_text(blocked.unwrap_or_default())
                            .clicked()
                        {
                            match self.submit(engine, engine_name, queue, check) {
                                Ok(()) => close = true,
                                Err(error) => self.error = Some(error),
                            }
                        }
                    }
                });
            });
        if close {
            self.open = false;
            self.error = None;
            self.manifest = None;
            self.preparing = None;
            self.buildx = None;
            self.pending_buildx = None;
        }
    }

    fn prepare_upload(&mut self, ui: &Ui, engine: &Engine) -> Result<(), String> {
        if !matches!(engine, Engine::Remote(_)) || !self.draft.upload {
            return Err("Select an SSH engine for a context upload.".into());
        }
        let root = PathBuf::from(self.draft.directory.trim());
        if !root.is_absolute() {
            return Err("Enter an absolute local project folder.".into());
        }
        let dockerfile = self
            .draft
            .resolved_dockerfile(engine)
            .ok_or("Enter a Dockerfile path relative to the local project folder.")?;
        self.manifest = None;
        let (send, receive) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let ctx = ui.ctx().clone();
        std::thread::Builder::new()
            .name("docker-context-review".into())
            .spawn(move || {
                let result =
                    super::context_upload::Manifest::review(&root, &dockerfile, &worker_cancel);
                let _ = send.send(result);
                ctx.request_repaint();
            })
            .map_err(|error| error.to_string())?;
        self.preparing = Some(UploadReview { receive, cancel });
        Ok(())
    }

    fn submit(
        &mut self,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        check: bool,
    ) -> Result<(), String> {
        let mut spec = self.draft.clone();
        spec.dockerfile = spec
            .resolved_dockerfile(engine)
            .ok_or("Enter a Dockerfile path relative to the project folder.")?;
        spec.validate(engine)?;
        let upload = if spec.upload {
            let manifest = self
                .manifest
                .as_ref()
                .filter(|manifest| manifest.dockerfile == spec.dockerfile)
                .ok_or("Review the upload before starting the build.")?;
            Some(Arc::clone(manifest))
        } else {
            None
        };
        let show_job_output = spec.secret_file.trim().is_empty();
        self.enqueue(
            engine_name,
            queue,
            Request {
                engine: engine.clone(),
                spec,
                progress: Arc::new(Mutex::new(Progress {
                    show_job_output,
                    ..Progress::default()
                })),
                check,
                upload,
                recipe: None,
            },
        )
        .map(|_| ())
    }

    pub(super) fn submit_dockerize(
        &mut self,
        queue: &mut JobQueue,
        engine: Engine,
        directory: String,
        tag: String,
        context: ReviewedContext,
        console: (ServerConsole, egui::Context),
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
        let (owner, ctx) = console;
        let progress = Progress {
            show_job_output: true,
            console: Some((owner, ctx, engine_name.clone())),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_existing_dockerfile_keeps_local_upload_selected() {
        let mut builds = Builds::default();
        builds.open_existing("local project".into(), "app:dev".into(), true);
        assert!(builds.open && builds.draft.upload);
        assert_eq!(builds.draft.directory, "local project");
        assert!(builds.manifest.is_none());

        builds.open_existing("/remote/project".into(), "app:dev".into(), false);
        assert!(builds.open && !builds.draft.upload);
        assert_eq!(builds.draft.directory, "/remote/project");
    }

    #[test]
    fn build_command_keeps_options_and_paths_separate() {
        let spec = BuildSpec {
            dockerfile: "some folder/Dockerfile".into(),
            tag: "fixture:dev".into(),
            pull: true,
            ..BuildSpec::default()
        };
        let engine = Engine::Local(super::super::EngineTarget::new("default").unwrap());
        let command = spec.command(&engine, "rawjson", false);
        assert!(command
            .argv()
            .windows(2)
            .any(|pair| pair == ["--file", "some folder/Dockerfile"]));
        assert!(command.argv().iter().any(|arg| arg == "--load"));
        assert!(command.argv().iter().any(|arg| arg == "--pull"));
        assert!(!valid_dockerfile("../outside"));
    }

    #[test]
    fn windows_project_paths_use_the_same_relative_name_in_the_manifest_and_build() {
        assert_eq!(
            normalize_dockerfile(r".\docker files\Dockerfile", true).as_deref(),
            Some("docker files/Dockerfile"),
        );
        assert_eq!(
            normalize_dockerfile("./docker files/Dockerfile", false).as_deref(),
            Some("docker files/Dockerfile"),
        );
        assert!(normalize_dockerfile(r".\Dockerfile", false).is_none());
        assert!(normalize_dockerfile(r"..\Dockerfile", true).is_none());
        assert!(normalize_dockerfile(r"C:\Dockerfile", true).is_none());
        assert!(normalize_dockerfile(r"\\host\share\Dockerfile", true).is_none());
    }

    #[test]
    fn progress_accepts_structured_vertices_and_plain_output() {
        assert_eq!(
            summarize("{\"vertexes\":[{\"name\":\"COPY . .\",\"cached\":true}]}\nplain"),
            "Cached · COPY . .\nplain\n"
        );
    }

    #[test]
    fn buildx_help_gates_check_and_falls_back_to_plain_progress() {
        let modern = BuildxFeatures::from_help(
            "Usage: docker buildx build [OPTIONS] PATH\n  --check  Run checks\n  --progress string (plain, rawjson)",
        ).unwrap();
        assert!(modern.check);
        assert_eq!(modern.progress, "rawjson");
        let older = BuildxFeatures::from_help(
            "Usage: docker buildx build [OPTIONS] PATH\n  --check-unrelated\n  --progress string (auto, plain)",
        ).unwrap();
        assert!(!older.check);
        assert_eq!(older.progress, "plain");
        assert!(BuildxFeatures::from_help("Usage: docker [OPTIONS] COMMAND").is_none());
    }

    #[test]
    fn plain_build_progress_reports_the_last_redacted_line_in_jobs() {
        let progress = Arc::new(Mutex::new(Progress {
            show_job_output: true,
            ..Progress::default()
        }));
        update_progress(
            &progress,
            "#1 Reading context\nAuthorization: Bearer fixture-secret\n",
        );
        let progress = progress.lock().unwrap();
        assert_eq!(progress.summary.as_deref(), Some("#1 Reading context"));
        assert!(!progress.job_output.as_deref().unwrap().contains("fixture-secret"));
        assert_eq!(progress.job_output.as_deref(), Some(progress.log.as_str()));
    }

    #[test]
    fn builds_with_secret_files_do_not_retain_build_output() {
        let progress = Arc::new(Mutex::new(Progress::default()));
        update_progress(&progress, "arbitrary-value-printed-by-a-build-step\n");
        let progress = progress.lock().unwrap();
        assert!(progress.log.is_empty());
        assert!(progress.job_output.is_none());
    }

    #[test]
    fn dockerize_progress_only_reaches_the_bound_console() {
        let owner = Arc::new(Mutex::new(std::collections::VecDeque::new()));
        let other = Arc::new(Mutex::new(std::collections::VecDeque::<
            crate::service::LogEntry,
        >::new()));
        let progress = Arc::new(Mutex::new(Progress {
            show_job_output: true,
            console: Some((
                Arc::downgrade(&owner),
                egui::Context::default(),
                "fixture@example.invalid:2222 · rootless".into(),
            )),
            ..Progress::default()
        }));
        let text = r#"{"vertexes":[{"digest":"fixture","cached":true}]}"#;
        update_progress(&progress, text);
        update_progress(&progress, text);
        let logs = owner.lock().unwrap();
        assert_eq!(logs.len(), 1);
        assert!(logs[0]
            .text
            .starts_with("[Dockerize · fixture@example.invalid:2222 · rootless] "));
        assert!(other.lock().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn ssh_recipe_uses_a_private_stage_and_preserves_project_files() {
        let root = tempfile::Builder::new()
            .prefix("project's files ")
            .tempdir()
            .unwrap();
        let existing = root.path().join("Dockerfile");
        std::fs::write(&existing, "original\n").unwrap();
        std::fs::write(root.path().join(".dockerignore"), "custom.txt\n").unwrap();
        let recipe = super::super::dockerize_templates::Recipe {
            dockerfile: "FROM scratch\n# $HOME and quotes ' \"\n".into(),
            ignore: "**/.env*\n".into(),
            compose: None,
            warning: None,
        };
        let script = format!("{}\nprintf '%s\\n' \"$stage\"; cat -- \"$stage/Dockerfile\" \"$stage/Dockerfile.dockerignore\"", remote_recipe_setup(root.path().to_str().unwrap(), &recipe));
        let output = Command::new("sh").args(["-c", &script]).output().unwrap();
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout).unwrap();
        let (stage, files) = stdout.split_once('\n').unwrap();
        assert_eq!(
            files,
            format!(
                "{}custom.txt\n\n{}\nDockerfile\nDockerfile.dockerignore\n.dockerignore\n",
                recipe.dockerfile, recipe.ignore
            )
        );
        assert!(!Path::new(stage).exists());
        assert_eq!(std::fs::read_to_string(existing).unwrap(), "original\n");
    }
}
