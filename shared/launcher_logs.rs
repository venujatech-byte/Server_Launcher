use chrono::{DateTime, SecondsFormat, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Mutex, OnceLock, RwLock,
    },
    thread,
    time::{Duration, Instant},
};

const LIVE_LIMIT: usize = 5_000;
const FILE_NAME: &str = "launcher-logs.jsonl";
const SAVE_EVERY: Duration = Duration::from_millis(250);
const PUBLISH_EVERY: Duration = Duration::from_millis(100);
static LOGGER: OnceLock<Logger> = OnceLock::new();

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

impl Level {
    pub const ALL: [Self; 4] = [Self::Debug, Self::Info, Self::Warn, Self::Error];

    pub fn label(self) -> &'static str {
        match self {
            Self::Debug => "Debug",
            Self::Info => "Info",
            Self::Warn => "Warn",
            Self::Error => "Error",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    Launcher,
    ServerProcess,
    System,
    ServiceManager,
    RemoteDesktop,
}

impl Source {
    pub const ALL: [Self; 5] = [
        Self::Launcher,
        Self::ServerProcess,
        Self::System,
        Self::ServiceManager,
        Self::RemoteDesktop,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Launcher => "Launcher",
            Self::ServerProcess => "Server process",
            Self::System => "System",
            Self::ServiceManager => "Service manager",
            Self::RemoteDesktop => "Remote desktop",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Log,
    Command,
    Output,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Running,
    Success,
    Failed,
    Killed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stream {
    Stdout,
    Stderr,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandRun {
    pub run_id: u64,
    pub cmd: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub pid: Option<u32>,
    #[serde(with = "timestamp")]
    pub started_at: DateTime<Utc>,
    #[serde(with = "timestamp::optional")]
    pub ended_at: Option<DateTime<Utc>>,
    pub duration_ms: Option<u64>,
    pub exit_code: Option<i32>,
    pub status: Status,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OutputLine {
    #[serde(with = "timestamp")]
    pub ts: DateTime<Utc>,
    pub stream: Stream,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Machine {
    Local,
    Remote(String),
}

impl Machine {
    fn folder(&self, root: &Path) -> PathBuf {
        match self {
            Self::Local => root.join("local"),
            Self::Remote(id) => {
                use sha2::{Digest, Sha256};
                root.join("remote")
                    .join(format!("{:x}", Sha256::digest(id.as_bytes())))
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<Machine>,
    #[serde(with = "timestamp")]
    pub ts: DateTime<Utc>,
    pub level: Level,
    pub source: Source,
    pub server: Option<String>,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<CommandRun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<Vec<OutputLine>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogSettings {
    pub save_to_file: bool,
    pub max_file_mb: u32,
    pub files_to_keep: u32,
    pub min_level: Level,
    pub retention_days: u32,
    pub save_local: bool,
    pub save_remote: bool,
    pub save_commands: bool,
    pub save_output: bool,
    pub save_sources: [bool; Source::ALL.len()],
}

impl Default for LogSettings {
    fn default() -> Self {
        Self {
            save_to_file: true,
            max_file_mb: 10,
            files_to_keep: 5,
            min_level: Level::Debug,
            retention_days: 0,
            save_local: true,
            save_remote: true,
            save_commands: true,
            save_output: true,
            save_sources: [true; Source::ALL.len()],
        }
    }
}

impl LogSettings {
    fn saves(self, entry: &Entry) -> bool {
        self.save_to_file
            && entry.level >= self.min_level
            && self.save_sources[entry.source as usize]
            && (self.save_commands || entry.kind != Kind::Command)
            && (self.save_output || entry.kind != Kind::Output)
            && match entry.machine {
                Some(Machine::Local) => self.save_local,
                Some(Machine::Remote(_)) => self.save_remote,
                None => false,
            }
    }

    fn retention_cutoff(self) -> Option<DateTime<Utc>> {
        (self.retention_days != 0)
            .then(|| Utc::now() - chrono::Duration::days(i64::from(self.retention_days.min(3650))))
    }
}

struct Logger {
    folder: PathBuf,
    sender: Sender<Operation>,
    view: Arc<RwLock<View>>,
    sequence: AtomicU64,
}

#[derive(Default)]
struct View {
    machines: HashMap<Machine, MachineView>,
    warning: Option<String>,
}

#[derive(Default)]
struct MachineView {
    revision: u64,
    live: VecDeque<Arc<Entry>>,
    running: HashMap<u64, Arc<Entry>>,
    history: Arc<Vec<Arc<Entry>>>,
    published_since_read: usize,
    saved_since_read: bool,
}

enum Operation {
    Record(Entry),
    Configure(LogSettings),
    History(Machine, Option<DateTime<Utc>>, Sender<io::Result<()>>),
    ReleaseHistory(Machine),
    HistoryLoaded {
        machine: Machine,
        generation: u64,
        done: Sender<io::Result<()>>,
        result: io::Result<Vec<Arc<Entry>>>,
    },
    Clear {
        saved_only: bool,
        machine: Option<Machine>,
    },
    Flush(Sender<()>),
}

pub fn init(folder: PathBuf, settings: LogSettings) {
    LOGGER.get_or_init(|| {
        let (sender, receiver) = mpsc::channel();
        let view = Arc::new(RwLock::new(View::default()));
        let worker_folder = folder.clone();
        let worker_view = view.clone();
        let worker_sender = sender.clone();
        thread::spawn(move || {
            worker(
                worker_folder,
                settings,
                worker_view,
                worker_sender,
                receiver,
            );
        });
        Logger {
            folder,
            sender,
            view,
            sequence: AtomicU64::new(Utc::now().timestamp_nanos_opt().unwrap_or_default() as u64),
        }
    });
}

pub fn configure(settings: LogSettings) {
    send(Operation::Configure(settings));
}

pub fn folder() -> Option<PathBuf> {
    LOGGER.get().map(|logger| logger.folder.clone())
}

pub fn clear(saved_only: bool) {
    send(Operation::Clear {
        saved_only,
        machine: None,
    });
}

pub fn clear_scope(machine: &Machine) {
    send(Operation::Clear {
        saved_only: false,
        machine: Some(machine.clone()),
    });
}

pub fn flush() {
    let (sent, received) = mpsc::channel();
    send(Operation::Flush(sent));
    let _ = received.recv_timeout(Duration::from_secs(2));
}

pub fn warning() -> Option<String> {
    LOGGER.get()?.view.try_read().ok()?.warning.clone()
}

pub fn revision(machine: &Machine) -> Option<u64> {
    let Some(logger) = LOGGER.get() else {
        return Some(0);
    };
    let view = logger.view.try_read().ok()?;
    Some(view.machines.get(machine).map_or(0, |scope| scope.revision))
}

pub fn snapshot(machine: &Machine) -> (u64, Vec<Arc<Entry>>) {
    let Some(logger) = LOGGER.get() else {
        return (0, Vec::new());
    };
    let guard = logger.view.read().unwrap();
    let Some(view) = guard.machines.get(machine) else {
        return (0, Vec::new());
    };
    let history = view.history.clone();
    let mut recent = Vec::with_capacity(view.running.len() + view.live.len());
    recent.extend(view.running.values().cloned());
    recent.extend(view.live.iter().cloned());
    let revision = view.revision;
    drop(guard);
    (revision, merge_snapshot(&history, recent))
}

fn entry_key(entry: &Entry) -> (DateTime<Utc>, u64) {
    (entry.ts, entry.id)
}

fn log_time(time: DateTime<Utc>) -> DateTime<Utc> {
    // Live entries and their JSONL copies need the same timestamp for merging.
    DateTime::from_timestamp_millis(time.timestamp_millis()).unwrap_or(time)
}

fn merge_snapshot(mut history: &[Arc<Entry>], mut recent: Vec<Arc<Entry>>) -> Vec<Arc<Entry>> {
    recent.sort_unstable_by_key(|entry| entry_key(entry));
    // Running commands can already be present in the live ring.
    recent.dedup_by_key(|entry| entry_key(entry));
    let mut entries = Vec::with_capacity(history.len() + recent.len());
    for entry in recent {
        let key = entry_key(&entry);
        let before = history.partition_point(|saved| entry_key(saved) < key);
        entries.extend_from_slice(&history[..before]);
        history = &history[before..];
        // Command updates keep the original timestamp and ID.
        if history.first().is_some_and(|saved| entry_key(saved) == key) {
            history = &history[1..];
        }
        entries.push(entry);
    }
    entries.extend_from_slice(history);
    entries
}

/// One asynchronous disk read. Only signal after the worker installs the
/// snapshot, so Refresh can advance a paused window exactly once.
pub fn request_history(
    machine: &Machine,
    since: Option<DateTime<Utc>>,
) -> Receiver<io::Result<()>> {
    let (done, loaded) = mpsc::channel();
    send(Operation::History(machine.clone(), since, done));
    loaded
}

pub fn release_history(machine: &Machine) {
    send(Operation::ReleaseHistory(machine.clone()));
}

// A live-only row can evict a saved row. Count all publications, but only
// request a new snapshot when this machine has actually written something.
pub fn history_due(machine: &Machine) -> bool {
    LOGGER.get().is_some_and(|logger| {
        logger.view.try_read().is_ok_and(|view| {
            view.machines
                .get(machine)
                .is_some_and(|v| v.saved_since_read && v.published_since_read >= LIVE_LIMIT)
        })
    })
}

fn next_id() -> u64 {
    LOGGER
        .get()
        .map_or(0, |logger| logger.sequence.fetch_add(1, Ordering::Relaxed))
}

fn send(operation: Operation) {
    if let Some(logger) = LOGGER.get() {
        let _ = logger.sender.send(operation);
    }
}

pub fn record(level: Level, source: Source, server: Option<&str>, message: impl AsRef<str>) {
    record_for(Machine::Local, level, source, server, message);
}

pub fn record_remote(
    level: Level,
    source: Source,
    host_id: &str,
    server: Option<&str>,
    message: impl AsRef<str>,
) {
    record_for(
        Machine::Remote(host_id.to_owned()),
        level,
        source,
        server,
        message,
    );
}

fn record_for(
    machine: Machine,
    level: Level,
    source: Source,
    server: Option<&str>,
    message: impl AsRef<str>,
) {
    if LOGGER.get().is_none() {
        return;
    }
    send(Operation::Record(Entry {
        id: next_id(),
        machine: Some(machine),
        ts: Utc::now(),
        level,
        source,
        server: server.map(str::to_owned),
        kind: Kind::Log,
        message: message.as_ref().to_owned(),
        command: None,
        output: None,
        run_id: None,
    }));
}

#[derive(Clone)]
pub struct Run(Arc<RunState>);

struct RunState {
    machine: Machine,
    source: Source,
    server: Option<String>,
    child: OnceLock<crate::runtime_work::ChildReceipt>,
    metadata: Mutex<CommandRun>,
    started: Instant,
    secrets: RwLock<Vec<String>>,
}

impl Drop for RunState {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.secrets.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).zeroize();
    }
}

impl Run {
    pub fn new(command: &Command, source: Source, server: Option<&str>) -> Self {
        Self::for_machine(command, source, Machine::Local, server)
    }

    pub fn remote(
        command: &Command,
        source: Source,
        host_id: &str,
        server: Option<&str>,
    ) -> Self {
        Self::for_machine(command, source, Machine::Remote(host_id.to_owned()), server)
    }

    fn for_machine(
        command: &Command,
        source: Source,
        machine: Machine,
        server: Option<&str>,
    ) -> Self {
        let cmd = command.get_program().to_string_lossy().into_owned();
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let (args, mut secrets) = redact_args(&cmd, &args);
        secrets.extend(command.get_envs().filter_map(|(name, value)| {
            value
                .filter(|_| secret_name(&name.to_string_lossy()))
                .map(|value| value.to_string_lossy().into_owned())
                .filter(|value| !value.is_empty())
        }));
        secrets.sort_unstable_by_key(|value| std::cmp::Reverse(value.len()));
        secrets.dedup();
        let scrub = |text: &str| redact_known(text, &secrets);
        let cwd = command
            .get_current_dir()
            .map(Path::to_path_buf)
            .or_else(|| std::env::current_dir().ok())
            .map_or_else(String::new, |path| scrub(&path.to_string_lossy()));
        let metadata = CommandRun {
            run_id: next_id(),
            cmd: scrub(&cmd),
            args: args.iter().map(|arg| scrub(arg)).collect(),
            cwd,
            pid: None,
            started_at: Utc::now(),
            ended_at: None,
            duration_ms: None,
            exit_code: None,
            status: Status::Running,
        };
        Self(Arc::new(RunState {
            machine,
            source,
            server: server.map(str::to_owned),
            child: OnceLock::new(),
            metadata: Mutex::new(metadata),
            started: Instant::now(),
            secrets: RwLock::new(secrets),
        }))
    }

    fn log_label(&self, known: &[String]) -> Option<String> {
        self.0.server.as_deref().map(|name| redact_known(name, known))
    }

    pub fn event(&self, level: Level, message: impl AsRef<str>) {
        let known = self.0.secrets.read().unwrap();
        let message = redact_known(message.as_ref(), &known);
        record_for(
            self.0.machine.clone(),
            level,
            self.0.source,
            self.log_label(&known).as_deref(),
            message,
        );
    }

    pub fn started(&self, pid: u32) {
        let mut metadata = self.0.metadata.lock().unwrap();
        if metadata.ended_at.is_none() {
            self.0.child.get_or_init(crate::runtime_work::ChildReceipt::start);
            metadata.pid = Some(pid);
            self.publish(&mut metadata);
        }
    }

    pub fn redact_secret(&self, secret: &str) {
        if secret.is_empty() {
            return;
        }
        let mut known = self.0.secrets.write().unwrap();
        if !known.iter().any(|item| item == secret) {
            known.push(secret.into());
            known.sort_unstable_by_key(|value| std::cmp::Reverse(value.len()));
        }
    }

    /// Sanitize a line for an application console without changing the subprocess stream.
    pub fn redact_output_for_display(&self, line: &str) -> String {
        redact_known(line, &self.0.secrets.read().unwrap())
    }

    pub fn line(&self, stream: Stream, line: &str) {
        if LOGGER.get().is_none() {
            return;
        }
        let ts = Utc::now();
        let run_id = self.0.metadata.lock().unwrap().run_id;
        let known = self.0.secrets.read().unwrap();
        let text = redact_known(line, &known);
        send(Operation::Record(Entry {
            id: next_id(),
            machine: Some(self.0.machine.clone()),
            ts,
            source: self.0.source,
            server: self.log_label(&known),
            level: if stream == Stream::Stderr {
                Level::Error
            } else if text
                .trim_start()
                .get(..4)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("warn"))
            {
                Level::Warn
            } else {
                Level::Info
            },
            kind: Kind::Output,
            message: text.clone(),
            command: None,
            output: Some(vec![OutputLine { ts, stream, text }]),
            run_id: Some(run_id),
        }));
    }

    pub fn finish(&self, exit: Option<ExitStatus>, killed: bool) {
        let mut metadata = self.0.metadata.lock().unwrap();
        if metadata.ended_at.is_some() {
            return;
        }
        if let Some(receipt) = self.0.child.get() {
            receipt.finish(exit.is_some());
        }
        metadata.ended_at = Some(Utc::now());
        metadata.duration_ms =
            Some(self.0.started.elapsed().as_millis().min(u64::MAX as u128) as u64);
        metadata.exit_code = exit.as_ref().and_then(ExitStatus::code);
        metadata.status = if killed || exit.as_ref().is_some_and(|status| status.code().is_none()) {
            Status::Killed
        } else if exit.as_ref().is_some_and(ExitStatus::success) {
            Status::Success
        } else {
            Status::Failed
        };
        self.publish(&mut metadata);
    }

    fn publish(&self, metadata: &mut CommandRun) {
        // Callers may register secrets after constructing the Run. Scrub
        // before formatting argv or cloning structured data for any sink.
        let known = self.0.secrets.read().unwrap();
        if !known.is_empty() {
            for field in [&mut metadata.cmd, &mut metadata.cwd]
                .into_iter()
                .chain(&mut metadata.args)
            {
                redact_in_place(field, &known);
            }
        }
        let message = std::iter::once(metadata.cmd.clone())
            .chain(metadata.args.iter().map(|arg| {
                if arg.is_empty() || arg.chars().any(char::is_whitespace) {
                    format!("{arg:?}")
                } else {
                    arg.clone()
                }
            }))
            .collect::<Vec<_>>()
            .join(" ");
        send(Operation::Record(Entry {
            id: metadata.run_id,
            machine: Some(self.0.machine.clone()),
            ts: metadata.started_at,
            level: match metadata.status {
                Status::Failed => Level::Error,
                Status::Killed => Level::Warn,
                _ => Level::Info,
            },
            source: self.0.source,
            server: self.log_label(&known),
            kind: Kind::Command,
            message,
            command: Some(metadata.clone()),
            output: None,
            run_id: Some(metadata.run_id),
        }));
    }
}

fn worker(
    folder: PathBuf,
    mut settings: LogSettings,
    view: Arc<RwLock<View>>,
    sender: Sender<Operation>,
    receiver: Receiver<Operation>,
) {
    let mut visible = Vec::new();
    let mut unsaved = Vec::new();
    let mut next_publish = Instant::now() + PUBLISH_EVERY;
    let mut next_save = Instant::now() + SAVE_EVERY;
    let mut history_reads = HashMap::new();
    let mut generation = 0_u64;
    let mut disk_warning = false;
    let mut next_prune = Instant::now();

    loop {
        let now = Instant::now();
        if now >= next_publish {
            publish(&view, &mut visible);
            next_publish = now + PUBLISH_EVERY;
        }
        if now >= next_prune {
            if let Some(cutoff) = settings.retention_cutoff() {
                if let Err(error) = visit_log_folders(&folder, |path| prune_logs(path, cutoff)) {
                    set_warning(&view, Some(format!("Could not expire saved logs: {error}")));
                }
                for scope in view.write().unwrap().machines.values_mut() {
                    let first = scope.history.partition_point(|entry| entry.ts < cutoff);
                    if first > 0 {
                        Arc::make_mut(&mut scope.history).drain(..first);
                        scope.revision = scope.revision.wrapping_add(1);
                    }
                }
            }
            next_prune = now + Duration::from_secs(3600);
        }
        if now >= next_save {
            save(&folder, &settings, &view, &mut unsaved, &mut disk_warning);
            next_save = now + SAVE_EVERY;
        }
        let wait = next_publish
            .min(next_save)
            .min(next_prune)
            .saturating_duration_since(Instant::now());
        let operation = match receiver.recv_timeout(wait) {
            Ok(operation) => operation,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                save(&folder, &settings, &view, &mut unsaved, &mut disk_warning);
                break;
            }
        };
        match operation {
            Operation::Record(mut entry) => {
                entry.ts = log_time(entry.ts);
                redact_entry(&mut entry);
                let entry = Arc::new(entry);
                if settings.saves(&entry) {
                    unsaved.push(entry.clone());
                }
                visible.push(entry);
            }
            Operation::Configure(updated) => {
                unsaved.retain(|entry| updated.saves(entry));
                if settings.retention_days != updated.retention_days {
                    next_prune = Instant::now();
                    history_reads.clear();
                }
                if !updated.save_to_file && disk_warning {
                    set_warning(&view, None);
                    disk_warning = false;
                }
                settings = updated;
            }
            Operation::History(machine, since, done) => {
                generation = generation.wrapping_add(1);
                let current = generation;
                history_reads.insert(machine.clone(), current);
                // A disk read can race the next save. Keep counting from the
                // first queued row already published, even if it was evicted.
                let pending = unsaved
                    .iter()
                    .find(|row| row.machine.as_ref() == Some(&machine))
                    .filter(|row| !visible.iter().any(|item| Arc::ptr_eq(row, item)));
                if let Some(scope) = view.write().unwrap().machines.get_mut(&machine) {
                    scope.saved_since_read = false;
                    scope.published_since_read = pending.map_or(0, |row| {
                        scope
                            .live
                            .iter()
                            .rev()
                            .position(|item| Arc::ptr_eq(row, item))
                            .map_or(LIVE_LIMIT, |index| index + 1)
                    });
                }
                let since = since.max(settings.retention_cutoff());
                let path = machine.folder(&folder);
                let tx = sender.clone();
                crate::runtime_work::spawn(move || {
                    let result = load_history(&path, since, &machine);
                    let _ = tx.send(Operation::HistoryLoaded {
                        machine,
                        generation: current,
                        done,
                        result,
                    });
                });
            }
            Operation::ReleaseHistory(machine) => {
                history_reads.remove(&machine);
                let previous = view
                    .write()
                    .unwrap()
                    .machines
                    .get_mut(&machine)
                    .map(|scope| {
                        scope.revision = scope.revision.wrapping_add(1);
                        std::mem::take(&mut scope.history)
                    });
                drop(previous);
            }
            Operation::HistoryLoaded {
                machine,
                generation: loaded,
                done,
                result,
            } if history_reads.get(&machine) == Some(&loaded) => {
                history_reads.remove(&machine);
                let loaded = result.map(|history| {
                    let mut guard = view.write().unwrap();
                    let scoped = guard.machines.entry(machine).or_default();
                    let previous = std::mem::replace(&mut scoped.history, Arc::new(history));
                    scoped.revision = scoped.revision.wrapping_add(1);
                    drop(guard);
                    drop(previous);
                });
                let _ = done.send(loaded);
            }
            Operation::HistoryLoaded { .. } => {}
            Operation::Clear {
                saved_only,
                machine,
            } => {
                let keep = |entry: &Arc<Entry>| {
                    machine
                        .as_ref()
                        .is_some_and(|machine| entry.machine.as_ref() != Some(machine))
                };
                unsaved.retain(keep);
                if saved_only {
                    publish(&view, &mut visible);
                } else {
                    visible.retain(keep);
                }
                let deletion = if let Some(machine) = &machine {
                    history_reads.remove(machine);
                    delete_files(&machine.folder(&folder))
                } else {
                    history_reads.clear();
                    delete_all_logs(&folder)
                };
                let mut guard = view.write().unwrap();
                for (key, scoped) in &mut guard.machines {
                    if machine.as_ref().is_none_or(|machine| machine == key) {
                        scoped.history = Arc::default();
                        scoped.saved_since_read = false;
                        scoped.published_since_read = 0;
                        if !saved_only {
                            scoped.live.clear();
                            scoped.running.clear();
                        }
                        scoped.revision = scoped.revision.wrapping_add(1);
                    }
                }
                guard.warning = deletion
                    .err()
                    .map(|error| format!("Could not delete saved logs: {error}"));
                disk_warning = false;
            }
            Operation::Flush(done) => {
                publish(&view, &mut visible);
                save(&folder, &settings, &view, &mut unsaved, &mut disk_warning);
                let _ = done.send(());
            }
        }
    }
}

fn publish(view: &RwLock<View>, visible: &mut Vec<Arc<Entry>>) {
    if visible.is_empty() {
        return;
    }
    let mut view = view.write().unwrap();
    for entry in visible.drain(..) {
        let Some(machine) = &entry.machine else {
            continue;
        };
        let view = view.machines.entry(machine.clone()).or_default();
        view.revision = view.revision.wrapping_add(1);
        view.published_since_read = view.published_since_read.saturating_add(1);
        if let Some(command) = &entry.command {
            if command.status == Status::Running {
                view.running.insert(entry.id, entry.clone());
            } else {
                view.running.remove(&entry.id);
            }
            view.live.retain(|prior| prior.id != entry.id);
            if let Ok(index) = view
                .history
                .binary_search_by_key(&entry_key(&entry), |saved| entry_key(saved))
            {
                Arc::make_mut(&mut view.history)[index] = entry.clone();
            }
        }
        view.live.push_back(entry);
        if view.live.len() > LIVE_LIMIT {
            view.live.pop_front();
        }
    }
}

fn set_warning(view: &RwLock<View>, warning: Option<String>) {
    let mut view = view.write().unwrap();
    if view.warning != warning {
        view.warning = warning;
    }
}

fn save(
    folder: &Path,
    settings: &LogSettings,
    view: &RwLock<View>,
    records: &mut Vec<Arc<Entry>>,
    disk_warning: &mut bool,
) {
    if records.is_empty() {
        return;
    }
    let mut batches = HashMap::<Machine, Vec<Arc<Entry>>>::new();
    for entry in records.drain(..) {
        if let Some(machine) = &entry.machine {
            batches.entry(machine.clone()).or_default().push(entry);
        }
    }
    let mut result = Ok(());
    for (machine, batch) in batches {
        if let Err(error) = append_batch(
            &machine.folder(folder),
            &batch,
            u64::from(settings.max_file_mb.clamp(1, 1024)) * 1024 * 1024,
            settings.files_to_keep.clamp(1, 50),
        ) {
            result = Err(error);
        } else {
            let mut guard = view.write().unwrap();
            let scope = guard.machines.entry(machine).or_default();
            scope.saved_since_read = true;
        }
    }
    match result {
        Ok(()) if *disk_warning => {
            set_warning(view, None);
            *disk_warning = false;
        }
        Ok(()) => (),
        Err(error) => {
            set_warning(
                view,
                Some(format!(
                    "Could not save logs. Live logs remain in memory. {error}"
                )),
            );
            *disk_warning = true;
        }
    }
}

fn log_path(folder: &Path, index: u32) -> PathBuf {
    if index == 0 {
        folder.join(FILE_NAME)
    } else {
        folder.join(format!("{FILE_NAME}.{index}"))
    }
}

fn log_files(folder: &Path) -> io::Result<Vec<(u32, PathBuf)>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let index = if name == FILE_NAME {
            Some(0)
        } else {
            name.strip_prefix(FILE_NAME)
                .and_then(|suffix| suffix.strip_prefix('.'))
                .and_then(|suffix| suffix.parse::<u32>().ok())
                .filter(|index| *index > 0)
        };
        if let Some(index) = index {
            files.push((index, entry.path()));
        }
    }
    files.sort_unstable_by_key(|(index, _)| std::cmp::Reverse(*index));
    Ok(files)
}

fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        outcome => outcome,
    }
}

fn delete_files(folder: &Path) -> io::Result<()> {
    let mut result = Ok(());
    for (_, path) in log_files(folder)? {
        if let Err(error) = remove_file(&path) {
            result = Err(error);
        }
    }
    result
}

fn delete_all_logs(folder: &Path) -> io::Result<()> {
    visit_log_folders(folder, delete_files)
}

fn visit_log_folders(
    folder: &Path,
    mut visit: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<()> {
    visit(folder)?;
    visit(&Machine::Local.folder(folder))?;
    let dirs = match fs::read_dir(folder.join("remote")) {
        Ok(dirs) => dirs,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for dir in dirs {
        let dir = dir?;
        if dir.file_type()?.is_dir() {
            visit(&dir.path())?;
        }
    }
    Ok(())
}

fn prune_logs(folder: &Path, cutoff: DateTime<Utc>) -> io::Result<()> {
    let expired =
        |line: &[u8]| serde_json::from_slice::<Entry>(line).is_ok_and(|entry| entry.ts < cutoff);
    let mut line = Vec::new();
    for (_, path) in log_files(folder)? {
        let file = File::open(&path)?;
        let mut reader = BufReader::new(file);
        let mut first_expired = false;
        while reader.read_until(b'\n', &mut line)? != 0 {
            first_expired = expired(&line);
            line.clear();
            if first_expired {
                break;
            }
        }
        if !first_expired {
            continue;
        }
        drop(reader);
        let mut reader = BufReader::new(File::open(&path)?);
        let mut temp = tempfile::NamedTempFile::new_in(folder)?;
        let mut output = BufWriter::new(temp.as_file_mut());
        let mut kept = false;
        while reader.read_until(b'\n', &mut line)? != 0 {
            if !expired(&line) {
                kept = true;
                output.write_all(&line)?;
            }
            line.clear();
        }
        output.flush()?;
        drop(output);
        drop(reader);
        if kept {
            temp.persist(&path).map_err(|error| error.error)?;
        } else {
            remove_file(&path)?;
        }
    }
    Ok(())
}

fn rotate(folder: &Path, keep: u32) -> io::Result<()> {
    for (index, path) in log_files(folder)? {
        if index >= keep - 1 {
            remove_file(&path)?;
        } else {
            fs::rename(path, log_path(folder, index + 1))?;
        }
    }
    Ok(())
}

fn append_batch(
    folder: &Path,
    records: &[Arc<Entry>],
    max_bytes: u64,
    keep: u32,
) -> io::Result<()> {
    let mut directory = fs::DirBuilder::new();
    directory.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut directory, 0o700);
    directory.create(folder)?;
    for (index, path) in log_files(folder)? {
        if index >= keep {
            remove_file(&path)?;
        }
    }
    let path = log_path(folder, 0);
    let open = || {
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&path)?;
        let bytes = file.metadata()?.len();
        Ok::<_, io::Error>((BufWriter::new(file), bytes))
    };
    let (mut output, mut bytes) = open()?;
    let mut encoded = Vec::new();
    for entry in records {
        encoded.clear();
        serde_json::to_writer(&mut encoded, entry.as_ref())?;
        encoded.push(b'\n');
        let next = encoded.len() as u64;
        if bytes > 0 && bytes.saturating_add(next) > max_bytes {
            output.flush()?;
            drop(output);
            rotate(folder, keep)?;
            (output, bytes) = open()?;
        }
        output.write_all(&encoded)?;
        bytes += next;
    }
    output.flush()
}

fn load_history(
    folder: &Path,
    since: Option<DateTime<Utc>>,
    machine: &Machine,
) -> io::Result<Vec<Arc<Entry>>> {
    let mut positions = HashMap::new();
    let mut entries = Vec::new();
    let mut line = Vec::new();
    // log_files returns oldest first: later command updates replace earlier
    // ones. Keep only one ID index across all rotated files.
    for (_, path) in log_files(folder)? {
        let mut reader = match File::open(path) {
            Ok(file) => BufReader::new(file),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        loop {
            line.clear();
            if reader.read_until(b'\n', &mut line)? == 0 {
                break;
            }
            if let Ok(mut entry) = serde_json::from_slice::<Entry>(&line) {
                entry.ts = log_time(entry.ts);
                if entry.machine.as_ref() == Some(machine)
                    && since.is_none_or(|since| entry.ts >= since)
                {
                    let index = *positions.entry(entry.id).or_insert(entries.len());
                    if index == entries.len() {
                        entries.push(Arc::new(entry));
                    } else {
                        entries[index] = Arc::new(entry);
                    }
                }
            }
        }
    }
    drop(positions);
    entries.sort_unstable_by_key(|e| entry_key(e));
    for entry in &mut entries {
        redact_entry(Arc::make_mut(entry));
    }
    Ok(entries)
}

const REDACTED: &str = "[REDACTED]";

fn secret_name(name: &str) -> bool {
    let name = name
        .trim_start_matches('-')
        .to_ascii_lowercase()
        .replace('-', "_");
    [
        "password",
        "passwd",
        "passphrase",
        "token",
        "api_key",
        "apikey",
        "secret",
        "authorization",
        "sshpass",
        "sudopass",
        "private_key",
        "access_key",
        "pgpassword",
        "mysql_pwd",
    ]
    .iter()
    .any(|key| {
        name == *key
            || name
                .strip_suffix(*key)
                .is_some_and(|prefix| prefix.ends_with('_'))
    })
}

fn redact_args(executable: &str, args: &[String]) -> (Vec<String>, Vec<String>) {
    let executable = Path::new(executable)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let sshpass = executable.eq_ignore_ascii_case("sshpass");
    let curl = executable.eq_ignore_ascii_case("curl");
    let mut next_secret = false;
    let mut secrets = Vec::new();
    let redacted = args
        .iter()
        .map(|arg| {
            if std::mem::take(&mut next_secret) {
                if !arg.is_empty() {
                    secrets.push(arg.clone());
                }
                return REDACTED.to_owned();
            }
            if let Some((key, value)) = arg.split_once('=') {
                if secret_name(key) {
                    if !value.is_empty() {
                        secrets.push(value.to_owned());
                    }
                    return format!("{key}={REDACTED}");
                }
            }
            if sshpass {
                if let Some(value) = arg.strip_prefix("-p").filter(|value| !value.is_empty()) {
                    secrets.push(value.to_owned());
                    return format!("-p{REDACTED}");
                }
            }
            if arg.starts_with('-')
                && (secret_name(arg)
                    || (sshpass && arg == "-p")
                    || (curl && matches!(arg.as_str(), "-u" | "--user" | "--proxy-user")))
            {
                next_secret = true;
            }
            for capture in secret_assignment_pattern().captures_iter(arg) {
                let value = capture[2].trim_matches(['\'', '"']);
                if !value.is_empty() && value != REDACTED {
                    secrets.push(value.to_owned());
                }
            }
            redact(arg)
        })
        .collect();
    (redacted, secrets)
}

fn redact_known(text: &str, secrets: &[String]) -> String {
    let mut text = text.to_owned();
    redact_in_place(&mut text, secrets);
    text
}

fn redact_in_place(text: &mut String, secrets: &[String]) {
    use zeroize::Zeroize;
    for secret in secrets {
        if !secret.is_empty() && secret != REDACTED && text.contains(secret) {
            let masked = text.replace(secret, REDACTED);
            text.zeroize();
            *text = masked;
        }
    }
}

fn secret_assignment_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(concat!(
            r#"(?i)((?:--|\b)(?:[\w-]+[_-])?(?:password|passwd|passphrase|token|api[-_ ]?key|client[-_ ]?secret|pgpassword|mysql_pwd|sshpass|private_key|access_key)\b["']?\s*(?:[=:]\s*|\s+))"#,
            r#"("(?:\\.|[^"\\])*"|'[^']*'|[^\s&,;'"}]+)"#,
        )).unwrap()
    })
}

fn redact(text: &str) -> String {
    static PATTERNS: OnceLock<[(Regex, &'static str); 3]> = OnceLock::new();
    let patterns = PATTERNS.get_or_init(|| {
        [
            (
                Regex::new(r#"(?i)(\b(?:proxy-)?authorization\s*["']?\s*[:=]\s*)[^\r\n]+"#)
                    .unwrap(),
                "${1}[REDACTED]",
            ),
            (
                Regex::new(r#"(?i)(\b(?:bearer|basic)\s+)[A-Za-z0-9._~+/=-]{4,}"#).unwrap(),
                "${1}[REDACTED]",
            ),
            (
                Regex::new(r#"(?i)(\b[a-z][a-z0-9+.-]*://[^/:\s@]+:)[^/\s@]+@"#).unwrap(),
                "${1}[REDACTED]@",
            ),
        ]
    });
    let secret_pattern = (secret_assignment_pattern(), "${1}[REDACTED]");
    let mut result = std::borrow::Cow::Borrowed(text);
    for (regex, replacement) in patterns
        .iter()
        .map(|(regex, replacement)| (regex, *replacement))
        .chain(std::iter::once(secret_pattern))
    {
        let updated = regex.replace_all(&result, replacement);
        if let std::borrow::Cow::Owned(updated) = updated {
            result = std::borrow::Cow::Owned(updated);
        }
    }
    result.into_owned()
}

fn redact_entry(entry: &mut Entry) {
    entry.message = redact(&entry.message);
    if let Some(server) = &mut entry.server {
        *server = redact(server);
    }
    if let Some(command) = &mut entry.command {
        command.cmd = redact(&command.cmd);
        command.cwd = redact(&command.cwd);
        command.args = redact_args(&command.cmd, &command.args).0;
    }
    if let Some(output) = &mut entry.output {
        for line in output {
            line.text = redact(&line.text);
        }
    }
}

mod timestamp {
    use super::*;

    pub(super) fn serialize<S: serde::Serializer>(
        time: &DateTime<Utc>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&time.to_rfc3339_opts(SecondsFormat::Millis, true))
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<DateTime<Utc>, D::Error> {
        let raw = String::deserialize(deserializer)?;
        parse(&raw)
    }

    fn parse<E: serde::de::Error>(raw: &str) -> Result<DateTime<Utc>, E> {
        DateTime::parse_from_rfc3339(raw)
            .map(|time| time.with_timezone(&Utc))
            .map_err(E::custom)
    }

    pub(super) mod optional {
        use super::*;

        pub(crate) fn serialize<S: serde::Serializer>(
            time: &Option<DateTime<Utc>>,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            time.map(|time| time.to_rfc3339_opts(SecondsFormat::Millis, true))
                .serialize(serializer)
        }

        pub(crate) fn deserialize<'de, D: serde::Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<DateTime<Utc>>, D::Error> {
            Option::<String>::deserialize(deserializer)?
                .as_deref()
                .map(parse)
                .transpose()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u64, message: &str) -> Arc<Entry> {
        Arc::new(Entry {
            id,
            machine: Some(Machine::Local),
            ts: Utc::now() - chrono::Duration::seconds(1),
            level: Level::Info,
            source: Source::Launcher,
            server: None,
            kind: Kind::Log,
            message: message.into(),
            command: None,
            output: None,
            run_id: None,
        })
    }

    #[test]
    fn console_output_can_hide_registered_credentials() {
        let run = Run::new(&Command::new("fixture"), Source::Launcher, None);
        let fixture = "synthetic ' sudo fixture";
        run.redact_secret(fixture);
        assert_eq!(
            run.redact_output_for_display(&format!("received: {fixture}")),
            "received: [REDACTED]"
        );
        assert_eq!(run.redact_output_for_display("normal output"), "normal output");
    }

    #[test]
    fn redacts_format_and_known_command_secrets() {
        for (raw, secret) in [
            ("--password 'three secret words'", "three secret words"),
            ("API_KEY=value", "value"),
            ("PGPASSWORD=postgres-password", "postgres-password"),
            ("https://server:key@localhost/", "key@"),
            ("Authorization: Digest username=admin", "username=admin"),
            ("Authorization: Bearer mytoken", "mytoken"),
            (r#"{"access_token":"secret-value"}"#, "secret-value"),
        ] {
            assert!(!redact(raw).contains(secret), "{raw}");
        }
        let args = ["-p".into(), "secret".into(), "user@server".into()];
        let (redacted, known) = redact_args("/usr/bin/sshpass", &args);
        assert_eq!(redacted, ["-p", REDACTED, "user@server"]);
        assert_eq!(redact_known("secret echoed", &known), "[REDACTED] echoed");
        let args = ["-c".into(), "run --password 'nested secret'".into()];
        let (redacted, known) = redact_args("sh", &args);
        assert!(!redacted[1].contains("nested secret"));
        assert_eq!(redact_known("nested secret", &known), REDACTED);
    }

    #[test]
    fn merges_history_with_live_entries_in_timestamp_order() {
        let first = entry(30, "older entry");
        let mut saved = (*entry(10, "saved command")).clone();
        saved.ts = first.ts + chrono::Duration::seconds(1);
        let mut updated = saved.clone();
        updated.message = "finished command".into();
        let mut last = (*entry(20, "new live entry")).clone();
        last.ts = saved.ts + chrono::Duration::seconds(1);
        let updated = Arc::new(updated);
        let entries = merge_snapshot(
            &[first, Arc::new(saved)],
            vec![Arc::new(last), updated.clone(), updated],
        );
        assert_eq!(
            entries.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            [30, 10, 20]
        );
        assert_eq!(entries[1].message, "finished command");
    }

    #[test]
    fn saved_and_live_copies_merge_at_the_same_precision() {
        let mut live = (*entry(7, "original")).clone();
        live.ts = DateTime::from_timestamp(1_800_000_000, 123_456_789).unwrap();
        let saved: Entry = serde_json::from_str(&serde_json::to_string(&live).unwrap()).unwrap();
        assert_ne!(live.ts, saved.ts);
        live.ts = log_time(live.ts);
        live.message = "updated".into();
        let mut repeat = live.clone();
        repeat.id = 8;
        let merged = merge_snapshot(&[Arc::new(saved)], vec![Arc::new(live), Arc::new(repeat)]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].message, "updated");
        assert_eq!(merged[1].id, 8);
    }

    #[test]
    fn saves_only_selected_machines_sources_and_record_types() {
        let mut settings: LogSettings = serde_json::from_str(r#"{"max_file_mb":4}"#).unwrap();
        let mut entry = (*entry(1, "command")).clone();
        entry.source = Source::RemoteDesktop;
        entry.kind = Kind::Command;
        entry.machine = Some(Machine::Remote("remote".into()));
        assert!(settings.saves(&entry));
        settings.save_remote = false;
        assert!(!settings.saves(&entry));
        settings.save_remote = true;
        settings.save_sources[Source::RemoteDesktop as usize] = false;
        assert!(!settings.saves(&entry));
        settings.save_sources[Source::RemoteDesktop as usize] = true;
        settings.save_output = false;
        assert!(settings.saves(&entry));
        entry.kind = Kind::Output;
        assert!(!settings.saves(&entry));
    }

    #[test]
    fn age_limit_removes_old_records_from_mixed_files() {
        let folder = tempfile::tempdir().unwrap();
        let cutoff = DateTime::from_timestamp_millis(
            (Utc::now() - chrono::Duration::days(7)).timestamp_millis(),
        )
        .unwrap();
        let mut older = (*entry(1, "expired")).clone();
        older.ts = cutoff - chrono::Duration::seconds(1);
        let mut boundary = (*entry(2, "keep")).clone();
        boundary.ts = cutoff;
        let recent = entry(3, "recent");
        append_batch(
            folder.path(),
            &[recent, Arc::new(older), Arc::new(boundary)],
            1024 * 1024,
            3,
        )
        .unwrap();
        prune_logs(folder.path(), cutoff).unwrap();
        let records = load_history(folder.path(), None, &Machine::Local).unwrap();
        assert_eq!(
            records.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            [2, 3]
        );
    }

    #[test]
    fn rotates_and_skips_corrupt_records() {
        let folder = tempfile::tempdir().unwrap();
        for id in 0..5 {
            append_batch(folder.path(), &[entry(id, "new record")], 1, 3).unwrap();
        }
        let files = log_files(folder.path()).unwrap();
        assert_eq!(files.len(), 3);
        OpenOptions::new()
            .append(true)
            .open(log_path(folder.path(), 0))
            .unwrap()
            .write_all(b"not JSON\n\xff\n")
            .unwrap();
        let history = load_history(folder.path(), None, &Machine::Local).unwrap();
        assert_eq!(
            history.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            [2, 3, 4]
        );
        append_batch(folder.path(), &[entry(3, "updated")], 4096, 3).unwrap();
        let recent = load_history(folder.path(), None, &Machine::Local).unwrap();
        assert_eq!(recent.len(), 3);
        assert_eq!(
            recent.iter().find(|e| e.id == 3).unwrap().message,
            "updated"
        );
        assert!(
            load_history(folder.path(), Some(Utc::now()), &Machine::Local)
                .unwrap()
                .is_empty()
        );
        delete_files(folder.path()).unwrap();
        assert!(log_files(folder.path()).unwrap().is_empty());
    }

    #[test]
    fn routes_live_and_saved_logs_by_machine_id() {
        let remote = Machine::Remote("test-host-id".into());
        let local_entry = entry(1, "local");
        let mut remote_entry = (*entry(2, "remote")).clone();
        remote_entry.machine = Some(remote.clone());
        let remote_entry = Arc::new(remote_entry);
        let view = RwLock::new(View::default());
        publish(&view, &mut vec![local_entry.clone(), remote_entry.clone()]);
        let scoped = view.read().unwrap();
        assert_eq!(scoped.machines[&Machine::Local].live[0].id, 1);
        assert_eq!(scoped.machines[&remote].live[0].id, 2);

        let directory = tempfile::tempdir().unwrap();
        let local_folder = Machine::Local.folder(directory.path());
        let remote_folder = remote.folder(directory.path());
        append_batch(&local_folder, &[local_entry], 1024 * 1024, 2).unwrap();
        append_batch(&remote_folder, &[remote_entry], 1024 * 1024, 2).unwrap();
        let local = load_history(&local_folder, None, &Machine::Local).unwrap();
        let remote_records = load_history(&remote_folder, None, &remote).unwrap();
        assert_eq!(local.len(), 1);
        assert_eq!(local[0].id, 1);
        assert_eq!(remote_records.len(), 1);
        assert_eq!(remote_records[0].id, 2);
        delete_files(&local_folder).unwrap();
        assert!(load_history(&remote_folder, None, &remote)
            .unwrap()
            .iter()
            .any(|entry| entry.id == 2));
        assert_ne!(
            Machine::Local.folder(directory.path()),
            remote.folder(directory.path())
        );
    }

    #[test]
    fn keeps_only_last_five_thousand_live_entries() {
        let view = RwLock::new(View::default());
        let mut entries = (0..=LIVE_LIMIT as u64).map(|id| entry(id, "")).collect();
        publish(&view, &mut entries);
        let view = view.read().unwrap();
        let local = &view.machines[&Machine::Local];
        assert_eq!(local.live.len(), LIVE_LIMIT);
        assert_eq!(local.live.front().unwrap().id, 1);
    }
}
