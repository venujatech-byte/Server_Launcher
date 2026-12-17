use crate::config::ServerConfig;
use crate::launcher_logs::{self, Level, Run, Source, Stream};
use chrono::Local;
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use sysinfo::{Pid, ProcessesToUpdate, System};

mod health;
mod lifecycle;
#[cfg(target_os = "linux")]
mod pty_master;
mod streams;
mod terminal;
#[cfg(test)]
mod tests;

#[cfg(not(unix))]
use crate::service_platform::spawn_child;
#[cfg(target_os = "linux")]
pub(crate) use health::get_proc_rss_kb_linux;
pub(crate) use streams::*;
pub(crate) use terminal::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    Stopped,
    Starting,
    Running,
    Stopping,
    Errored,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogKind {
    Launcher,
    Stdout,
    Stderr,
    Stdin,
    Error,
    Warning,
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub text: Arc<str>,
    pub timestamp: Arc<str>,
    pub kind: LogKind,
}

const MAX_LOG_ENTRY_BYTES: usize = 8 * 1024;

impl LogEntry {
    pub fn new(mut text: String, kind: LogKind) -> Self {
        const TRUNCATED: &str = " … [truncated]";
        if text.len() > MAX_LOG_ENTRY_BYTES {
            let mut end = MAX_LOG_ENTRY_BYTES - TRUNCATED.len();
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text.push_str(TRUNCATED);
        }
        let timestamp = Local::now().format("%H:%M:%S").to_string();
        Self {
            text: text.into(),
            timestamp: timestamp.into(),
            kind,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ProcessIdentity {
    key: String,
    command: String,
    cwd: String,
    pid: u32,
    start_time: u64,
}

impl ProcessIdentity {
    fn matches(&self, config: &ServerConfig, pid: u32, start_time: u64) -> bool {
        self.pid == pid && pid > 0 && self.start_time > 0 && self.start_time == start_time
            && self.key == config.key && self.command == config.command && self.cwd == config.cwd
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum ProcessRecord {
    Identity(ProcessIdentity),
    Legacy(u32),
}

impl ProcessRecord {
    fn pid(&self) -> u32 {
        match self { Self::Identity(identity) => identity.pid, Self::Legacy(pid) => *pid }
    }
}

fn validate_server_key(key: &str) -> std::io::Result<()> {
    if key.is_empty() || key == "." || key == ".." || key.chars().any(|c| {
        c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
    }) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "Invalid server key for process record"));
    }
    Ok(())
}

fn pid_file(config: &ServerConfig) -> std::io::Result<std::path::PathBuf> {
    validate_server_key(&config.key)?;
    Ok(std::env::temp_dir().join(format!("launcher_{}.pid", config.key)))
}

fn read_process_record(config: &ServerConfig) -> Option<ProcessRecord> {
    serde_json::from_str(&std::fs::read_to_string(pid_file(config).ok()?).ok()?).ok()
}

fn write_process_record(config: &ServerConfig, pid: u32) -> std::io::Result<()> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), false, sysinfo::ProcessRefreshKind::nothing());
    let process = sys.process(Pid::from_u32(pid)).filter(|p| p.start_time() > 0)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "Process identity unavailable"))?;
    let identity = ProcessIdentity {
        key: config.key.clone(), command: config.command.clone(), cwd: config.cwd.clone(),
        pid, start_time: process.start_time(),
    };
    write_identity(config, &identity)
}

fn write_identity(config: &ServerConfig, identity: &ProcessIdentity) -> std::io::Result<()> {
    use std::io::Write;
    let path = pid_file(config)?;
    let mut temp = tempfile::NamedTempFile::new_in(std::env::temp_dir())?;
    temp.write_all(&serde_json::to_vec(identity)?)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map(|_| ()).map_err(|error| error.error)
}

// sysinfo 0.31 computes Linux CPU percentages only during an All refresh.
// Keep this scheduled: extra refreshes reset the per-process CPU time baselines.
pub fn refresh_process_metrics(sys: &mut System) {
    let refresh = sysinfo::ProcessRefreshKind::nothing().with_cpu();
    #[cfg(not(target_os = "linux"))]
    let refresh = refresh.with_memory();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh);
}

fn process_tree_pids(root: Pid, parents: impl IntoIterator<Item = (Pid, Option<Pid>)>) -> Vec<Pid> {
    let parents: Vec<_> = parents.into_iter().collect();
    let mut tree = vec![root];
    let mut index = 0;
    while index < tree.len() {
        for &(pid, parent) in &parents {
            if parent == Some(tree[index]) && !tree.contains(&pid) { tree.push(pid); }
        }
        index += 1;
    }
    tree
}

fn refresh_process_alive(pid: u32) -> bool {
    // Keep liveness probes separate so they cannot overwrite the CPU sampling baseline.
    let mut sys = System::new();
    // Targeted sysinfo refreshes retain dead entries, so presence in the cache is not enough.
    let updated = sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), false, sysinfo::ProcessRefreshKind::nothing());
    updated > 0 && sys.process(Pid::from_u32(pid)).is_some_and(|p| p.status() != sysinfo::ProcessStatus::Zombie)
}

fn legacy_process_matches(config: &ServerConfig, command: &[std::ffi::OsString], cwd: Option<&std::path::Path>) -> bool {
    if config.command.trim().is_empty() { return false; }
    let expected_cwd = std::fs::canonicalize(&config.cwd).ok();
    let actual_cwd = cwd.and_then(|path| std::fs::canonicalize(path).ok());
    if expected_cwd.is_none() || expected_cwd != actual_cwd { return false; }
    let args: Vec<_> = command.iter().map(|arg| arg.to_string_lossy()).collect();
    let shell_command = args.windows(2).any(|pair| {
        (pair[0] == "-c" || pair[0].eq_ignore_ascii_case("/C") || pair[0].eq_ignore_ascii_case("/K"))
            && pair[1] == config.command
    });
    let wrapper = std::env::temp_dir().join(format!("launcher_{}.sh", config.key));
    shell_command || args.join(" ") == config.command
        || (config.own_console && command.iter().any(|arg| std::path::Path::new(arg) == wrapper))
}

// A port describes availability, never which config owns a process.
// Reject ambiguous legacy records rather than assigning the same PID to multiple configs.
pub fn reconnect_services(services: &mut [Service]) {
    let records: Vec<_> = services.iter().map(|service| {
        if service.state == ServiceState::Stopped { read_process_record(&service.config) } else { None }
    }).collect();
    let pids: Vec<_> = records.iter().flatten().map(ProcessRecord::pid).filter(|&pid| pid > 0).map(Pid::from_u32).collect();
    if pids.is_empty() { return; }
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), false, sysinfo::ProcessRefreshKind::nothing()
        .with_cmd(sysinfo::UpdateKind::Always).with_cwd(sysinfo::UpdateKind::Always));
    let candidates: Vec<_> = records.iter().zip(services.iter()).map(|(record, service)| {
        let record = record.as_ref()?;
        let process = sys.process(Pid::from_u32(record.pid()))?;
        if process.status() == sysinfo::ProcessStatus::Zombie { return None; }
        let matches = match record {
            ProcessRecord::Identity(identity) => identity.matches(&service.config, record.pid(), process.start_time()),
            ProcessRecord::Legacy(_) => legacy_process_matches(&service.config, process.cmd(), process.cwd()),
        };
        matches.then_some((record.pid(), process.start_time()))
    }).collect();
    let claimed: std::collections::HashSet<_> = services.iter().filter_map(|service| service.pid).collect();
    for (service, candidate) in services.iter_mut().zip(candidates.iter()) {
        if let Some((pid, start_time)) = candidate {
            if !claimed.contains(pid) && candidates.iter().filter(|candidate| candidate.is_some_and(|(other, _)| other == *pid)).count() == 1 {
                service.attach_existing(*pid, *start_time);
            } else {
                service.append_log(format!("[launcher] Cannot reconnect: PID {} is claimed by multiple server configs. Start this server explicitly to record its identity.", pid), LogKind::Warning);
            }
        }
    }
}

pub struct Service {
    pub config: ServerConfig,
    pub state: ServiceState,
    pub pid: Option<u32>,
    pub port_open: bool,
    pub cpu_usage: f32,
    pub memory_mb: f32,
    pub started_at: Option<std::time::Instant>,

    pub logs: Arc<Mutex<VecDeque<LogEntry>>>,
    stdin_writer: Option<Arc<Mutex<Box<dyn Write + Send>>>>,
    child_handle: Option<Child>,
    command_run: Option<Run>,

    max_logs: usize,

    pub restart_at: Option<std::time::Instant>,
    pub crash_timestamps: Vec<std::time::Instant>,
    // Rate-limit TCP port probes to every 5 seconds
    last_port_check: std::time::Instant,
    last_health_log: Option<std::time::Instant>,
}

impl Service {
    #[cfg(target_os = "linux")]
    pub(crate) fn idle_for_close(&self) -> bool {
        matches!(self.state, ServiceState::Stopped | ServiceState::Errored)
            && self.pid.is_none()
            && self.child_handle.is_none()
            && self.restart_at.is_none()
    }

    pub fn new(config: ServerConfig) -> Self {
        Self {
            config,
            state: ServiceState::Stopped,
            pid: None,
            port_open: false,
            cpu_usage: 0.0,
            memory_mb: 0.0,
            started_at: None,
            logs: Arc::new(Mutex::new(VecDeque::new())),
            stdin_writer: None,
            child_handle: None,
            command_run: None,
            max_logs: 2000,
            restart_at: None,
            crash_timestamps: Vec::new(),
            // Initialize far in the past so first poll immediately checks the port
            last_port_check: std::time::Instant::now() - std::time::Duration::from_secs(10),
            last_health_log: None,
        }
    }

    pub fn append_log(&self, text: String, kind: LogKind) {
        let level = match kind {
            LogKind::Launcher => Some(Level::Info),
            LogKind::Warning => Some(Level::Warn),
            LogKind::Error => Some(Level::Error),
            _ => None,
        };
        if let Some(level) = level {
            launcher_logs::record(level, Source::Launcher, Some(&self.config.name), &text);
        }
        if text.contains('\n') || text.contains('\r') {
            for line in text.split(|c| c == '\n' || c == '\r') {
                let trimmed = line.trim_end();
                if !trimmed.is_empty() {
                    let entry = LogEntry::new(trimmed.to_string(), kind.clone());
                    if let Ok(mut logs) = self.logs.lock() {
                        if logs.len() >= self.max_logs {
                            logs.pop_front();
                        }
                        logs.push_back(entry);
                    }
                }
            }
        } else {
            let entry = LogEntry::new(text, kind);
            if let Ok(mut logs) = self.logs.lock() {
                if logs.len() >= self.max_logs {
                    logs.pop_front();
                }
                logs.push_back(entry);
            }
        }
    }

    pub fn clear_logs(&self) {
        if let Ok(mut logs) = self.logs.lock() {
            logs.clear();
        }
    }

    fn save_process_identity(&self, pid: u32) {
        if let Err(error) = write_process_record(&self.config, pid) {
            self.append_log(format!("[launcher] Could not save process identity: {}", error), LogKind::Warning);
        }
    }

    fn attach_existing(&mut self, pid: u32, start_time: u64) {
        if self.state == ServiceState::Running {
            return;
        }

        self.pid = Some(pid);
        self.state = ServiceState::Running;
        self.started_at = Some(std::time::Instant::now());
        self.port_open = self.config.port > 0;
        self.restart_at = None;
        // Allow port check to run soon after reconnect
        self.last_port_check = std::time::Instant::now() - std::time::Duration::from_secs(10);

        // Preserve the start time we verified; a fresh lookup could observe a reused PID.
        let identity = ProcessIdentity {
            key: self.config.key.clone(), command: self.config.command.clone(), cwd: self.config.cwd.clone(),
            pid, start_time,
        };
        if let Err(error) = write_identity(&self.config, &identity) {
            self.append_log(format!("[launcher] Could not save process identity: {}", error), LogKind::Warning);
        }
        let reason = "verified process identity from previous session";

        self.append_log(
            format!(
                "[launcher] Reconnected to previously running process (PID: {}, {}).",
                pid, reason
            ),
            LogKind::Launcher,
        );
        self.append_log(
            "[launcher] Terminal session re-attached. Controls and inputs are ready.".to_string(),
            LogKind::Launcher,
        );

        #[cfg(target_os = "linux")]
        {
            let logs = Arc::clone(&self.logs);
            let max_logs = self.max_logs;
            let server = self.config.name.clone();
            launcher_core::runtime_work::spawn(move || {
                let mut journal = Command::new("journalctl");
                journal.args(["-q", "-b", &format!("_PID={pid}"), "-n", "25", "--no-pager"])
                    .stdin(Stdio::null());
                let _ = execute_logged_action(&mut journal, logs, max_logs, Some(&server));
            });
        }
    }
}

pub(crate) enum SpawnedIo {
    #[cfg(unix)]
    Pty {
        reader: std::fs::File,
        writer: std::fs::File,
    },
    Piped {
        stdin: Option<ChildStdin>,
        stdout: Option<std::process::ChildStdout>,
        stderr: Option<std::process::ChildStderr>,
    },
}

#[cfg(unix)]
fn spawn_child(mut cmd: Command) -> std::io::Result<(Child, SpawnedIo)> {
    use std::os::unix::io::FromRawFd;

    let mut master = 0;
    let mut slave = 0;
    let res = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };

    if res == 0 {
        let ws = libc::winsize {
            ws_row: 24,
            ws_col: 120,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe { libc::ioctl(master, libc::TIOCSWINSZ, &ws) };

        let mut termios: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(slave, &mut termios) } == 0 {
            termios.c_lflag &= !libc::ECHO;
            unsafe { libc::tcsetattr(slave, libc::TCSANOW, &termios) };
        }

        let slave_in = unsafe { Stdio::from_raw_fd(libc::dup(slave)) };
        let slave_out = unsafe { Stdio::from_raw_fd(libc::dup(slave)) };
        let slave_err = unsafe { Stdio::from_raw_fd(slave) };

        cmd.stdin(slave_in);
        cmd.stdout(slave_out);
        cmd.stderr(slave_err);

        match cmd.spawn() {
            Ok(child) => {
                let master_write_fd = unsafe { libc::dup(master) };
                let master_writer = unsafe { std::fs::File::from_raw_fd(master_write_fd) };
                let master_reader = unsafe { std::fs::File::from_raw_fd(master) };
                return Ok((
                    child,
                    SpawnedIo::Pty {
                        reader: master_reader,
                        writer: master_writer,
                    },
                ));
            }
            Err(e) => {
                unsafe { libc::close(master); }
                return Err(e);
            }
        }
    }

    spawn_piped(cmd)
}

pub(crate) fn spawn_piped(mut cmd: Command) -> std::io::Result<(Child, SpawnedIo)> {
    cmd.stdin(Stdio::piped());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    Ok((child, SpawnedIo::Piped { stdin, stdout, stderr }))
}

pub fn prepare_environment(cmd: &mut Command, cwd_str: &str, env_vars: &HashMap<String, String>) {
    // Unbuffer Python and force UTF-8 output across all runtimes
    cmd.env("PYTHONUNBUFFERED", "1");
    cmd.env("PYTHONIOENCODING", "utf-8");
    cmd.env("FORCE_COLOR", "1");
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    cmd.env("EXPO_NO_TELEMETRY", "1");
    cmd.env_remove("CI");

    for (k, v) in env_vars {
        cmd.env(k, v);
    }

    if !cwd_str.is_empty() && cwd_str != "." {
        let cwd_path = std::path::Path::new(cwd_str);
        let mut path_additions = Vec::new();

        // Check virtualenv
        for folder in [".venv", "venv", "env", ".virtualenv"] {
            let venv_dir = cwd_path.join(folder);
            #[cfg(unix)]
            let bin_dir = venv_dir.join("bin");
            #[cfg(windows)]
            let bin_dir = venv_dir.join("Scripts");

            if bin_dir.is_dir() {
                path_additions.push(bin_dir.to_string_lossy().to_string());
                cmd.env("VIRTUAL_ENV", venv_dir.to_string_lossy().to_string());
                break;
            }
        }

        // Check node_modules/.bin
        let node_bin = cwd_path.join("node_modules").join(".bin");
        if node_bin.is_dir() {
            path_additions.push(node_bin.to_string_lossy().to_string());
        }

        if !path_additions.is_empty() {
            let current_path = std::env::var("PATH").unwrap_or_default();
            #[cfg(unix)]
            let sep = ":";
            #[cfg(windows)]
            let sep = ";";

            let new_path = format!("{}{}{}", path_additions.join(sep), sep, current_path);
            cmd.env("PATH", new_path);
        }
    }
}
