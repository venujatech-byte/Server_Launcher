use std::sync::{Arc, Condvar, Mutex};

#[derive(Clone, Copy, PartialEq, Eq)]
enum DownloadPhase {
    Downloading,
    Pausing,
    Paused,
    Cancelling,
    Applying,
}

struct DownloadControl {
    phase: Mutex<DownloadPhase>,
    changed: Condvar,
}

impl DownloadControl {
    fn new() -> Self {
        Self { phase: Mutex::new(DownloadPhase::Downloading), changed: Condvar::new() }
    }

    fn phase(&self) -> DownloadPhase {
        *self.phase.lock().unwrap()
    }

    fn transition(&self, from: DownloadPhase, to: DownloadPhase) {
        let mut phase = self.phase.lock().unwrap();
        if *phase == from {
            *phase = to;
            self.changed.notify_one();
        }
    }

    fn end_attempt(&self) -> DownloadPhase {
        use DownloadPhase::*;
        let mut phase = self.phase.lock().unwrap();
        match *phase {
            Downloading => *phase = Applying,
            Pausing => *phase = Paused,
            _ => {}
        }
        *phase
    }

    fn wait_until_resumed(&self) -> bool {
        let phase = self.phase.lock().unwrap();
        *self.changed.wait_while(phase, |phase| *phase == DownloadPhase::Paused).unwrap()
            != DownloadPhase::Cancelling
    }
}
use super::{ model::AppsEvent, package_jobs::{PackageJob, PackageJobs}, AppsManagerState};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::{process::{Command, Stdio}, sync::mpsc, thread};

#[derive(Default)]
pub(super) struct PackageInstaller {
    pub(super) open: bool,
    query: String,
    manager: Option<Manager>,
    completed_tab: bool,
    paused: bool,
    #[cfg(windows)]
    cancel: Option<mpsc::Sender<()>>,
    pub(super) sudo_password: String,
    probe: Option<mpsc::Receiver<Result<Manager, String>>>,
    download_control: Option<Arc<DownloadControl>>,
    confirmation: Option<Confirmation>,
    confirmation_backdrop: Option<egui::TextureHandle>,
    jobs: PackageJobs,
    selected: HashSet<String>,
    results: Vec<Package>,
    package_sizes: HashMap<String, PackageSize>,
    message: String,
    search: Option<mpsc::Receiver<Result<Vec<Package>, String>>>,
}

enum PackageSize {
    Pending(mpsc::Receiver<Option<String>>),
    Ready(Option<String>),
}

enum Confirmation {
    Remove(PackageJob),
    Install {
        manager: Manager,
        packages: Vec<(String, Option<String>)>,
        checked: usize,
        sizes: mpsc::Receiver<Option<String>>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Manager {
    #[cfg(windows)]
    Winget,
    Apt,
    Dnf(&'static str),
    Pacman,
}

impl Manager {
    pub(super) fn stored_name(self) -> &'static str {
        match self {
            #[cfg(windows)]
            Self::Winget => "winget",
            Self::Apt => "apt",
            Self::Dnf(binary) => binary,
            Self::Pacman => "pacman",
        }
    }

    pub(super) fn from_stored_name(name: &str) -> Option<Self> {
        match name {
            #[cfg(windows)]
            "winget" => Some(Self::Winget),
            "apt" => Some(Self::Apt),
            "dnf" => Some(Self::Dnf("dnf")),
            "dnf4" => Some(Self::Dnf("dnf4")),
            "dnf5" => Some(Self::Dnf("dnf5")),
            "pacman" => Some(Self::Pacman),
            _ => None,
        }
    }

    fn detect() -> Option<Self> {
        #[cfg(windows)]
        return Some(Self::Winget);

        #[cfg(target_os = "linux")]
        {
            let path = std::env::var_os("PATH")?;
            let exists = |name: &str| std::env::split_paths(&path).any(|dir| dir.join(name).is_file());
            if exists("apt-cache") && exists("apt-get") {
                return Some(Self::Apt);
            }
            if let Some(dnf) = super::linux::dnf_binary() {
                return Some(Self::Dnf(dnf));
            }
            if exists("pacman") {
                return Some(Self::Pacman);
            }
        }
        #[cfg(not(windows))]
        None
    }

    fn label(self) -> &'static str {
        match self {
            #[cfg(windows)]
            Self::Winget => "WinGet",
            Self::Apt => "APT",
            Self::Dnf(_) => "DNF",
            Self::Pacman => "Pacman",
        }
    }

    fn search(self, query: &str) -> Command {
        match self {
            #[cfg(windows)]
            Self::Winget => {
                let mut cmd = winget();
                cmd.args(["search", "--source", "winget", "--count", "50", "--disable-interactivity", "--query", query]);
                cmd
            }
            Self::Apt => {
                let mut cmd = Command::new("apt-cache");
                cmd.args(["search", "--names-only", "--", query]);
                cmd
            }
            Self::Dnf(dnf) => {
                let mut cmd = Command::new(dnf);
                cmd.args(["-q", "search", "--", query]);
                cmd
            }
            Self::Pacman => {
                let mut cmd = Command::new("pacman");
                cmd.args(["-Ss", "--", query]);
                cmd
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn install(self, package: &str) -> Result<Command, String> {
        use super::linux::package_command;
        let mut cmd = match self {
            Self::Apt => package_command("apt-get"),
            Self::Dnf(dnf) => package_command(dnf),
            Self::Pacman => package_command("pacman"),
            #[cfg(windows)]
            Self::Winget => unreachable!(),
        };
        match self {
            #[cfg(target_os = "linux")]
            Self::Apt => {
                let output = Command::new("apt-cache").args(["pkgnames", "--", package])
                    .output().map_err(|err| format!("Could not look up the package: {err}"))?;
                if !output.status.success() || !String::from_utf8_lossy(&output.stdout).lines().any(|name| name == package) {
                    return Err(format!("No exact APT package named {package}."));
                }
                cmd.args(["install", "--no-remove", "--no-download", "-y", "--", package])
            }
            #[cfg(target_os = "linux")]
            Self::Dnf(_) => cmd.args(["install", "--cacheonly", "-y", "--", package]),
            #[cfg(target_os = "linux")]
            Self::Pacman => {
                let lookup = Command::new("pacman").args(["-Si", "--", package])
                    .stdout(Stdio::null()).stderr(Stdio::null()).status()
                    .map_err(|err| format!("Could not look up the package: {err}"))?;
                if !lookup.success() {
                    return Err(format!("No exact Pacman package named {package}."));
                }
                cmd.args(["-S", "--needed", "--noconfirm", "--", package])
            }
        };
        Ok(cmd)
    }
    fn remove(self, package: &str) -> Command {
        #[cfg(target_os = "linux")]
        use super::linux::package_command;
        match self {
            #[cfg(windows)]
            Self::Winget => {
                let mut cmd = winget();
                cmd.args(["uninstall", "--source", "winget", "--exact", "--disable-interactivity", "--id", package]);
                cmd
            }
            #[cfg(not(target_os = "linux"))]
            _ => unreachable!("Remote package removal uses SSH"),
            #[cfg(target_os = "linux")]
            manager => {
                let (program, args): (&str, &[&str]) = match manager {
                    Self::Apt => ("apt-get", &["remove", "-y"]),
                    Self::Dnf(dnf) => (dnf, &["remove", "-y"]),
                    Self::Pacman => ("pacman", &["-R", "--noconfirm"]),
                };
                let mut cmd = package_command(program);
                cmd.args(args).args(["--", package]);
                cmd
            }
        }
    }

}

#[cfg(windows)]
fn winget() -> Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new("winget.exe");
    cmd.creation_flags(0x08000000);
    cmd
}

pub(super) fn valid_package(package: &str) -> bool {
    package.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && package.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".+_-".contains(&byte))
}

struct Package {
    name: String,
    id: String,
    version: String,
    detail: String,
}

fn package_row(manager: Manager, line: &str, _columns: &[usize]) -> Option<Package> {
    let (name, id, version, detail) = match manager {
        #[cfg(windows)]
        Manager::Winget => {
            let &[start_id, start_version, ..] = _columns else {
                return None;
            };
            let byte_at = |column| line.char_indices().nth(column).map_or(line.len(), |(index, _)| index);
            let id = byte_at(start_id);
            let version = byte_at(start_version);
            let detail = _columns.get(2).map_or(line.len(), |&column| byte_at(column));
            let cells = [line[..id].trim(), line[id..version].trim(), line[version..detail].trim(), line[detail..].trim()];
            if cells[..3].iter().any(|cell| cell.is_empty()) {
                return None;
            }
            (cells[0], cells[1], cells[2], cells[3])
        }
        Manager::Apt => {
            let (id, summary) = line.split_once(" - ")?;
            (id, id, "", summary)
        }
        Manager::Dnf(_) => {
            let (id, summary) = line.trim_start().split_once(|ch: char| ch == ':' || ch.is_whitespace())?;
            let summary = summary.trim_start().strip_prefix(':').unwrap_or(summary);
            let (name, _) = id.rsplit_once('.')?;
            (name, id, "", summary.trim())
        }
        Manager::Pacman => {
            let mut fields = line.split_whitespace();
            let (repo, id) = fields.next()?.split_once('/')?;
            (id, id, fields.next()?, repo)
        }
    };
    valid_package(id).then(|| Package {
        name: name.into(),
        id: id.into(),
        version: version.into(),
        detail: detail.into(),
    })
}

fn search_packages(manager: Manager, query: &str, host: Option<&crate::config::SshRemoteHost>) -> Result<Vec<Package>, String> {
    let command = manager.search(query);
    let output = if let Some(host) = host {
        let script = super::remote::shell_command(&command);
        crate::remote::ssh_probe_output(Some(host), crate::remote::build_ssh_command(host, &script), std::time::Duration::from_secs(45))
    } else {
        let mut command = command;
        command.stdin(Stdio::null()).output()
    }
        .map_err(|error| format!("Could not run {}: {error}", manager.label()))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let message = stderr.trim();
        return Err(if message.is_empty() {
            stdout.lines().filter(|line| !line.trim().is_empty()).last()
                .unwrap_or("No packages found.").trim().to_owned()
        } else {
            message.lines().take(6).collect::<Vec<_>>().join("\n")
        });
    }
    #[allow(unused_mut)]
    let mut lines = stdout.lines();
    #[allow(unused_mut)]
    let mut columns = Vec::new();
    #[cfg(windows)]
    if manager == Manager::Winget {
        // Use fixed column starts so package names can contain spaces.
        let mut header = "";
        for line in lines.by_ref() {
            if line.trim().len() >= 3 && line.trim().bytes().all(|b| b == b'-') {
                break;
            }
            header = line;
        }
        let mut previous_space = true;
        for (index, ch) in header.chars().enumerate() {
            if !ch.is_whitespace() && previous_space && index != 0 {
                columns.push(index);
            }
            previous_space = ch.is_whitespace();
        }
    }
    let mut ids = std::collections::HashSet::new();
    Ok(lines.filter_map(|line| package_row(manager, line, &columns))
        .filter(|package| ids.insert(package.id.clone()))
        .take(100)
        .collect())
}

fn package_download_size(manager: Manager, id: &str, host: Option<&crate::config::SshRemoteHost>) -> Option<String> {
    if !valid_package(id) {
        return None;
    }
    let (program, args): (&str, &[&str]) = match manager {
        Manager::Apt => ("apt-cache", &["--no-all-versions", "show"]),
        Manager::Dnf(dnf) => (dnf, &["-q", "repoquery", "--available", "--latest-limit=1", "--queryformat", "%{downloadsize}"]),
        Manager::Pacman => ("env", &["LC_ALL=C", "pacman", "-Si"]),
        #[cfg(windows)]
        Manager::Winget => return winget_download_size(id),
    };
    let mut command = Command::new(program);
    command.args(args).args(["--", id]);
    if let Some(host) = host {
        let script = super::remote::shell_command(&command);
        command = crate::remote::build_ssh_command(host, &script);
    }
    let output = crate::remote::ssh_probe_output(host, command, std::time::Duration::from_secs(10)).ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let bytes = match manager {
        Manager::Apt => text.lines().find_map(|line| line.strip_prefix("Size:")?.trim().parse::<u64>().ok())?,
        Manager::Dnf(_) => {
            let mut sizes = text.lines().filter_map(|line| line.trim().parse::<u64>().ok());
            let size = sizes.next()?;
            sizes.all(|other| other == size).then_some(size)?
        }
        Manager::Pacman => return text.lines().filter_map(|line| line.split_once(':'))
            .find(|(key, _)| key.trim() == "Download Size")
            .map(|(_, size)| size.trim().to_owned()),
        #[cfg(windows)]
        Manager::Winget => unreachable!(),
    };
    Some(super::actions::format_bytes(bytes))
}

#[cfg(windows)]
fn winget_download_size(id: &str) -> Option<String> {
    use std::{os::windows::process::CommandExt, time::Duration};
    let mut command = winget();
    command.args(["show", "--source", "winget", "--exact", "--disable-interactivity", "--id", id]);
    let output = crate::remote::ssh_probe_output(None, command, Duration::from_secs(10)).ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let url = text.lines().find_map(|line| line.trim().strip_prefix("Installer Url:").map(str::trim))?;
    let output = Command::new("curl.exe")
        .creation_flags(0x08000000)
        .args(["--disable", "--silent", "--head", "--location", "--fail", "--max-time", "8",
            "--proto", "=https,http", "--proto-redir", "=https,http", "--url", url])
        .stdin(Stdio::null()).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let headers = String::from_utf8_lossy(&output.stdout);
    let bytes = headers.lines().rev().take_while(|line| !line.starts_with("HTTP/"))
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.eq_ignore_ascii_case("Content-Length"))?
        .1.trim().parse::<u64>().ok()?;
    Some(super::actions::format_bytes(bytes))
}

impl PackageInstaller {
    pub(super) fn restore_downloads(&mut self, downloads: Vec<crate::config::PackageDownload>) {
        super::package_history::restore(&mut self.jobs, downloads);
    }

    pub(super) fn downloads(&self) -> Vec<crate::config::PackageDownload> {
        super::package_history::serialize(&self.jobs)
    }

    fn confirm_install(&mut self, manager: Manager, ids: Vec<String>, host: Option<crate::config::SshRemoteHost>, ctx: &egui::Context) {
        let (tx, sizes) = mpsc::channel();
        let packages = ids.iter().map(|id| (id.clone(), None)).collect();
        let known: Vec<_> = ids.iter().map(|id| match self.package_sizes.get(id) {
            Some(PackageSize::Ready(size)) => Some(size.clone()),
            _ => None,
        }).collect();
        let ctx = ctx.clone();
        launcher_core::runtime_work::spawn(move || {
            for (id, size) in ids.into_iter().zip(known) {
                if tx.send(size.unwrap_or_else(|| package_download_size(manager, &id, host.as_ref()))).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        self.confirmation = Some(Confirmation::Install { manager, packages, checked: 0, sizes });
    }

    pub(super) fn open(&mut self, host: Option<&crate::config::SshRemoteHost>) {
        if let Some(host) = host {
            self.open = true;
            if self.manager.is_none() && self.probe.is_none() {
                let host = host.clone();
                let (tx, rx) = mpsc::channel();
                self.probe = Some(rx);
                launcher_core::runtime_work::spawn(move || { let _ = tx.send(super::remote::detect_manager(&host)); });
            }
            return;
        }
        let manager = Manager::detect();
        if self.manager != manager {
            self.manager = manager;
            self.results.clear();
            self.package_sizes.clear();
            self.selected.clear();
            self.search = None;
            self.message.clear();
        }
        self.open = true;
    }

    pub(super) fn native_job_active(&self) -> bool {
        self.jobs.active.is_some()
    }

    pub(super) fn finish(&mut self, job_id: u64, success: bool, cancelled: bool) -> bool {
        if !self.jobs.finish(job_id, success, cancelled) {
            return false;
        }
        #[cfg(windows)]
        {
            self.cancel = None;
        }
        self.download_control = None;
        true
    }
}

// The elevated shell signals only the isolated download group. The package transaction is a separate command.
const DOWNLOAD_SCRIPT: &str = r#"
        exec 3<&0
        setsid -- "$@" </dev/null 3<&- &
        download=$!
        (if ! IFS= read -r cancel || [ "$cancel" = cancel ]; then
            kill -TERM "-$download" 2>/dev/null || kill -TERM "$download" 2>/dev/null
        fi) <&3 &
        watcher=$!
        wait "$download"
        result=$?
        kill "$watcher" 2>/dev/null
        wait "$watcher" 2>/dev/null
        exit "$result"
    "#;

fn download_packages(
    mut cmd: Command, host: Option<&crate::config::SshRemoteHost>, password: Option<&str>, control: &Arc<DownloadControl>,
    tx: &mpsc::Sender<AppsEvent>, ctx: &egui::Context,
) -> Result<bool, String> {
    use std::io::Write;
    cmd.stdin(Stdio::piped());
    let password = password.filter(|password| !password.is_empty()).map(|value| {
        crate::remote::validate_password_line(value).map(|()| value.to_owned())
    }).transpose()?;
    let control = Arc::clone(control);
    let mut watcher = None;
    let (done, stopped) = mpsc::channel();
    let run = match host {
        Some(host) => {
            let run = crate::launcher_logs::Run::remote(&cmd, crate::launcher_logs::Source::System, &host.id, Some(&host.name));
            crate::ssh_credentials::redact_host_secret(&run, &host);
            run
        }
        None => crate::launcher_logs::Run::new(&cmd, crate::launcher_logs::Source::System, None),
    };
    if let Some(password) = &password {
        run.redact_secret(password);
    }
    let status = super::actions::stream_command_status_with_run(&mut cmd, tx, ctx, run, |child| {
        let Some(mut input) = child.stdin.take() else { return };
        watcher = Some(thread::spawn(move || {
            if let Some(password) = password {
                let _ = writeln!(input, "{password}");
            }
            loop {
                if matches!(control.phase(), DownloadPhase::Pausing | DownloadPhase::Cancelling) {
                    let _ = input.write_all(b"cancel\n");
                    break;
                }
                if !matches!(stopped.recv_timeout(std::time::Duration::from_millis(50)), Err(mpsc::RecvTimeoutError::Timeout)) {
                    break;
                }
            }
        }));
    });
    let _ = done.send(());
    if let Some(watcher) = watcher {
        if watcher.join().is_err() {
            launcher_core::runtime_work::unconfirmed();
        }
    }
    status.map(|status| status.success())
}

fn download_command(manager: Manager, package: &str) -> Command {
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", DOWNLOAD_SCRIPT, "package-download"]);
    match manager {
        Manager::Apt => cmd.args(["apt-get", "install", "-y", "--no-remove", "--download-only"]),
        Manager::Dnf(dnf) => cmd.args([dnf, "install", "-y", "--downloadonly"]),
        _ => unreachable!("Provider has no managed download phase"),
    };
    cmd.args(["--", package]);
    cmd
}

fn run_download(
    mut command: impl FnMut() -> Command,
    host: Option<&crate::config::SshRemoteHost>,
    password: Option<&str>,
    control: Arc<DownloadControl>,
    tx: &mpsc::Sender<AppsEvent>,
    ctx: &egui::Context,
    apply: impl FnOnce() -> Result<(bool, bool), String>,
) -> Result<(bool, bool), String> {
    loop {
        if control.phase() == DownloadPhase::Cancelling {
            return Ok((false, true));
        }
        let downloaded = download_packages(command(), host, password, &control, tx, ctx);
        let phase = control.end_attempt();
        ctx.request_repaint();
        match phase {
            DownloadPhase::Applying => {
                return if downloaded? { apply() } else { Ok((false, false)) };
            }
            DownloadPhase::Paused if control.wait_until_resumed() => {}
            _ => return Ok((false, true)),
        }
    }
}

#[cfg(target_os = "linux")]
impl AppsManagerState {
    pub(crate) fn idle_for_close(&self) -> bool {
        !self.loading && !self.checking_updates && !self.task_running
            && self.confirm_uninstall.is_none() && self.confirm_clear_data.is_none()
            && !self.package_installer.open && self.package_installer.confirmation.is_none()
            && self.package_installer.jobs.active.is_none()
            && self.package_installer.jobs.queued.is_empty()
    }
}

pub(super) fn start_next(state: &mut AppsManagerState, ctx: &egui::Context) {
    let installer = &mut state.package_installer;
    if installer.jobs.active.is_some() || installer.paused || state.task_running || state.loading || state.checking_updates {
        return;
    }
    let Some(job) = installer.jobs.queued.pop_front() else { return };
    let PackageJob { job_id, package, manager, remove } = job.clone();
    installer.jobs.active = Some(job);
    state.task_running = true;
    #[cfg(windows)]
    let cancel_rx = {
        let (tx, rx) = mpsc::channel();
        installer.cancel = (!remove && manager == Manager::Winget).then_some(tx);
        rx
    };
    let download_control = {
        installer.download_control = (!remove && matches!(manager, Manager::Apt | Manager::Dnf(_)))
            .then(|| Arc::new(DownloadControl::new()));
        installer.download_control.clone()
    };
    let host = state.remote_host.clone();
    let password = installer.sudo_password.clone();
    let tx = state.tx.clone();
    let ctx = ctx.clone();
    launcher_core::runtime_work::spawn(move || {
        let action = if remove { "Uninstalling" } else { "Installing" };
        let _ = tx.send(AppsEvent::TaskStarted { title: format!("{action} {package}") });
        ctx.request_repaint();
        let run = |mut cmd: Command| {
            super::actions::stream_command_output(cmd.stdin(Stdio::null()), &tx, &ctx)
                .map(|success| (success, false))
        };
        let admission = host.as_ref().map_or(Ok(()), |_| crate::remote::validate_password_line(&password));
        let result = if let Err(error) = admission {
            Err(error.into())
        } else if let Some(host) = host {
            let apply = || super::remote::run_package(&host, manager, &package, remove, &password, &tx, &ctx)
                .map(|ok| (ok, false));
            if let Some(control) = download_control {
                super::remote::validate_install(&host, manager, &package).and_then(|()| {
                    run_download(
                        || super::remote::privileged_command(&host, &download_command(manager, &package), !password.is_empty()),
                        Some(&host), Some(&password), control, &tx, &ctx, apply,
                    )
                })
            } else {
                apply()
            }
        } else if remove {
            run(manager.remove(&package))
        } else {
            #[cfg(windows)]
            { super::winget_job::install(&package, cancel_rx, &tx, &ctx) }
            #[cfg(target_os = "linux")]
            {
                manager.install(&package).and_then(|install| {
                    let Some(control) = download_control else { return run(install) };
                    run_download(
                        || {
                            let download = download_command(manager, &package);
                            let mut cmd = super::linux::package_command("/bin/sh");
                            cmd.args(download.get_args());
                            cmd
                        },
                        None, None, control, &tx, &ctx, || run(install),
                    )
                })
            }
        };
        let (success, cancelled) = result.as_ref().copied().unwrap_or_default();
        let summary = match result {
            Ok((true, _)) if remove => format!("Uninstalled {package}."),
            Ok((true, _)) => format!("Installed {package}."),
            Ok((_, true)) => format!("Installation cancelled for {package}."),
            Ok((false, false)) if remove => format!("Uninstall failed for {package}. See the task log."),
            Ok((false, false)) => format!("Installation failed for {package}. See the task log."),
            Err(error) => error,
        };
        let _ = tx.send(AppsEvent::PackageFinished { job_id, success, cancelled, summary });
        ctx.request_repaint();
    });
}

type Palette = crate::theme::ThemePalette;

fn package_text(ui: &egui::Ui, text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).size(egui::TextStyle::Body.resolve(ui.style()).size)
}

fn minor_text(ui: &egui::Ui, text: impl Into<String>, palette: &Palette) -> egui::RichText {
    package_text(ui, text)
        .size((egui::TextStyle::Body.resolve(ui.style()).size - 2.0).max(10.0))
        .color(palette.text_muted)
}

fn section(ui: &mut egui::Ui, rect: egui::Rect, id: impl std::hash::Hash, layout: egui::Layout) -> egui::Ui {
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect).layout(layout));
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    child
}

fn focus_ring(ui: &egui::Ui, response: &egui::Response, radius: f32) {
    if response.has_focus() {
        ui.painter().rect_stroke(response.rect.shrink(1.0), radius, egui::Stroke::new(
            2.0_f32, egui::Color32::from_rgb(53, 132, 228),
        ));
    }
}

fn package_button(
    ui: &mut egui::Ui, text: impl Into<String>, size: egui::Vec2, fill: egui::Color32,
    text_color: egui::Color32, enabled: bool,
) -> egui::Response {
    let base = egui::TextStyle::Body.resolve(ui.style()).size;
    let text = text.into();
    let disabled_color = if text_color == egui::Color32::WHITE {
        text_color.gamma_multiply(0.75)
    } else {
        egui::Color32::from_rgb(111, 117, 134)
    };
    let button = egui::Button::new(egui::RichText::new(&text).size(base - 0.5).strong()
        .color(if enabled { text_color } else { disabled_color }))
        .fill(if enabled { fill } else { fill.gamma_multiply(0.45) })
        .stroke(egui::Stroke::NONE)
        .rounding(9.0)
        .truncate()
        .sense(if enabled { egui::Sense::click() } else { egui::Sense::hover() })
        .min_size(size);
    let response = ui.add(button);
    if !enabled {
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, false, &text));
        if response.contains_pointer() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
        }
    }
    focus_ring(ui, &response, 9.0);
    response
}

fn package_scroll(ui: &mut egui::Ui, height: f32, id: impl std::hash::Hash, body: impl FnOnce(&mut egui::Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().scroll = egui::style::ScrollStyle {
            bar_width: 6.0,
            floating_width: 6.0,
            bar_inner_margin: 2.0,
            dormant_background_opacity: 0.0,
            active_background_opacity: 0.0,
            interact_background_opacity: 0.0,
            dormant_handle_opacity: 0.0,
            foreground_color: false,
            ..egui::style::ScrollStyle::floating()
        };
        let widgets = &mut ui.visuals_mut().widgets;
        let thumb = egui::Color32::from_rgb(58, 62, 76);
        for widget in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active] {
            widget.bg_fill = thumb;
        }
        egui::ScrollArea::vertical().id_salt(id).max_height(height)
            .auto_shrink([false, false]).show(ui, body);
    });
}

fn result_columns(
    ui: &mut egui::Ui, width: f32, cells: [&str; 5], icon: Option<&egui::TextureHandle>,
    row: bool, selected: bool, status: Option<(&str, egui::Color32)>, id: egui::Id, palette: &Palette,
) -> bool {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, if row { 40.0 } else { 26.0 }), egui::Sense::hover());
    let check_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 20.0, rect.center().y), egui::vec2(28.0, rect.height()));
    let row_rect = egui::Rect::from_min_max(egui::pos2(check_rect.right(), rect.top()), rect.max);
    let row_response = ui.interact(row_rect, id, egui::Sense { focusable: false, ..if row { egui::Sense::click() } else { egui::Sense::hover() } });
    let checkbox = row.then(|| ui.interact(check_rect, id.with("checkbox"), egui::Sense::click()));
    let changed = row && (row_response.clicked() || checkbox.as_ref().is_some_and(egui::Response::clicked));
    let selected = selected ^ changed;
    if selected || row_response.hovered() || !row || checkbox.as_ref().is_some_and(egui::Response::hovered) {
        ui.painter().rect_filled(rect, 8.0, if selected {
            palette.accent.gamma_multiply(0.12)
        } else {
            palette.bg_card
        });
    }
    if let Some(response) = checkbox {
        let square = egui::Rect::from_center_size(check_rect.center(), egui::Vec2::splat(13.0));
        ui.painter().rect_filled(square, 5.0, if selected { palette.accent } else { palette.bg_button });
        if selected {
            ui.painter().text(square.center(), egui::Align2::CENTER_CENTER, crate::lucide::CHECK,
                egui::FontId::proportional(11.0), palette.accent_text);
        }
        if response.has_focus() {
            ui.painter().rect_stroke(square.expand(2.0), 6.0, egui::Stroke::new(
                2.0_f32, egui::Color32::from_rgb(53, 132, 228),
            ));
        }
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), selected, cells[0]));
    }
    let available = (rect.width() - 46.0).max(0.0);
    let name = available * 0.28;
    let package = available * 0.25;
    let version = available * 0.13;
    let size = (available * 0.15).max(58.0).min(available - name - package - version);
    let detail = available - name - package - version - size;
    let mut x = check_rect.right() + 4.0;
    for (index, (text, width)) in cells.into_iter().zip([name, package, version, detail, size]).enumerate() {
        let cell = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2((width - 6.0).max(0.0), rect.height()));
        let mut ui = section(ui, cell, id.with(index), egui::Layout::left_to_right(egui::Align::Center));
        if row && index == 0 {
            if let Some(icon) = icon {
                ui.image((icon.id(), egui::Vec2::splat(13.0)));
            } else {
                ui.label(egui::RichText::new(crate::lucide::PACKAGE).color(palette.accent));
            }
            if let Some((label, color)) = status {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width().max(0.0), 26.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add(egui::Label::new(package_text(ui, text).strong()).truncate()).on_hover_text(text);
                        ui.add(egui::Label::new(egui::RichText::new(label).size(10.0).color(color)).truncate())
                            .on_hover_text(label);
                    },
                );
            } else {
                ui.add(egui::Label::new(package_text(&ui, text).strong()).truncate()).on_hover_text(text);
            }
        } else {
            let display = if text.is_empty() { "—" } else { text };
            let label = if !row || text.is_empty() {
                minor_text(&ui, display, palette)
            } else {
                package_text(&ui, display).color(palette.text_secondary)
            };
            ui.add(egui::Label::new(label).truncate()).on_hover_text(text);
        }
        x += width;
    }
    changed
}

fn state_chip(ui: &mut egui::Ui, label: &str, color: egui::Color32) {
    egui::Frame::none().fill(color.gamma_multiply(0.15)).rounding(11.0)
        .inner_margin(egui::Margin::symmetric(10.0, 2.0))
        .show(ui, |ui| {
            ui.set_min_height(15.0);
            ui.add(egui::Label::new(egui::RichText::new(label).size(10.0).color(color)).truncate());
        });
}

fn item_card(ui: &mut egui::Ui, width: f32, palette: &Palette, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none().fill(palette.bg_card).rounding(12.0).inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_width(width - 20.0);
            body(ui);
        });
}

fn download_panel(
    ui: &mut egui::Ui, installer: &mut PackageInstaller, latest_output: Option<&str>,
    rect: egui::Rect, palette: &Palette,
) {
    use DownloadPhase::*;
    ui.painter().rect_filled(rect, 14.0, palette.bg_subtle);
    let inner = rect.shrink(12.0);
    let top_down = egui::Layout::top_down(egui::Align::Min);
    let mut ui = section(ui, inner, "manager", top_down);
    ui.set_width(inner.width());
    ui.horizontal(|ui| {
        ui.label(package_text(ui, crate::lucide::DOWNLOAD).color(palette.accent));
        let title = package_text(ui, "Download manager")
            .size(egui::TextStyle::Body.resolve(ui.style()).size + 1.0).strong();
        ui.add(egui::Label::new(title).truncate());
    });
    ui.add_space(4.0);
    egui::Frame::none().fill(palette.bg_card).rounding(10.0).inner_margin(4.0)
        .show(&mut ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let tab_width = (inner.width() - 8.0) / 2.0;
            let active = installer.jobs.queued.len() + usize::from(installer.jobs.active.is_some());
            ui.horizontal(|ui| {
                for (completed, label) in [
                    (false, format!("Active ({active})")),
                    (true, format!("Completed ({})", installer.jobs.completed.len())),
                ] {
                    let selected = installer.completed_tab == completed;
                    if package_button(ui, label, egui::vec2(tab_width, 24.0),
                        if selected { palette.accent } else { palette.bg_card },
                        if selected { palette.accent_text } else { palette.text_secondary }, true).clicked()
                    {
                        installer.completed_tab = completed;
                    }
                }
            });
        });
    let queue_buttons = !installer.completed_tab && (!installer.jobs.queued.is_empty() || installer.paused);
    let mut list = inner;
    list.min.y = ui.cursor().top() + 8.0;
    list.max.y -= if queue_buttons { 38.0 } else { 0.0 };
    list.max.x += 8.0;
    list.min.y = list.min.y.min(list.max.y);
    let mut list_ui = section(&mut ui, list, "list", top_down);
    list_ui.spacing_mut().item_spacing.y = 8.0;
    package_scroll(&mut list_ui, list.height(), "package_download_queue", |ui| {
        if installer.completed_tab {
            if installer.jobs.completed.is_empty() {
                ui.centered_and_justified(|ui| ui.label(minor_text(ui, "No completed installations.", palette)));
            }
            for (job, success, cancelled) in &installer.jobs.completed {
                ui.push_id(job.job_id, |ui| item_card(ui, inner.width(), palette, |ui| {
                    let (status, color) = match (*success, *cancelled, job.remove) {
                        (true, _, true) => ("Uninstalled", palette.success),
                        (true, _, false) => ("Installed", palette.success),
                        (_, true, _) => ("Cancelled", palette.text_muted),
                        (_, _, true) => ("Uninstall failed", palette.danger),
                        _ => ("Install failed", palette.danger),
                    };
                    ui.horizontal(|ui| {
                        let show_uninstall = *success && !job.remove;
                        let button_width = if show_uninstall {
                            let font = egui::FontId::proportional(egui::TextStyle::Body.resolve(ui.style()).size - 0.5);
                            ui.painter().layout_no_wrap("Uninstall".into(), font, palette.danger).size().x
                                + ui.spacing().button_padding.x * 2.0 + 3.0
                        } else { 0.0 };
                        if *success {
                            let (icon, _) = ui.allocate_exact_size(egui::Vec2::splat(22.0), egui::Sense::hover());
                            ui.painter().circle_filled(icon.center(), 11.0, palette.success.gamma_multiply(0.16));
                            ui.painter().text(icon.center(), egui::Align2::CENTER_CENTER, crate::lucide::CHECK,
                                egui::FontId::proportional(11.0), palette.success);
                        }
                        let width = (ui.available_width() - button_width
                            - if show_uninstall { ui.spacing().item_spacing.x } else { 0.0 }).max(0.0);
                        ui.allocate_ui_with_layout(egui::vec2(width, 30.0), top_down, |ui| {
                            ui.set_width(width);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.add(egui::Label::new(package_text(ui, &job.package).strong()).truncate()).on_hover_text(&job.package);
                            ui.label(egui::RichText::new(status).size(10.0).color(color));
                        });
                        if show_uninstall && package_button(ui, "Uninstall", egui::vec2(button_width, 26.0),
                            palette.danger_subtle, palette.danger, !installer.jobs.contains(&job.package)).clicked()
                        {
                            installer.confirmation = Some(Confirmation::Remove(job.clone()));
                        }
                    });
                }));
            }
        } else {
            if let Some(job) = &installer.jobs.active {
                item_card(ui, inner.width(), palette, |ui| {
                    let phase = installer.download_control.as_ref().map(|control| control.phase());
                    let (status, color) = match phase {
                        Some(Downloading) => ("Downloading packages", palette.accent),
                        Some(Pausing) => ("Pausing download…", palette.warning),
                        Some(Paused) => ("Download paused", palette.warning),
                        Some(Cancelling) => ("Cancelling download…", palette.warning),
                        Some(Applying) => ("Applying packages…", palette.accent),
                        None => ("Package manager running", palette.accent),
                    };
                    ui.add(egui::Label::new(package_text(ui, &job.package).strong()).truncate()).on_hover_text(&job.package);
                    state_chip(ui, status, color);
                    if let Some(output) = latest_output {
                        let size = (egui::TextStyle::Body.resolve(ui.style()).size - 2.0).max(10.0);
                        ui.add(egui::Label::new(egui::RichText::new(output).monospace().size(size).color(palette.text_muted)).truncate())
                            .on_hover_text(output);
                    }
                    let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 4.0), egui::Sense::hover());
                    ui.painter().rect_filled(bar, 2.0, palette.bg_button);
                    // The backend exposes phases and logs, with no bytes or percentage.
                    let segment = bar.width() * 0.22;
                    let offset = if matches!(phase, Some(Paused | Pausing | Cancelling)) {
                        0.0
                    } else {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
                        let time = ui.input(|input| input.time) as f32;
                        (bar.width() - segment) * (0.5 - 0.5 * (time * 3.0).cos())
                    };
                    ui.painter().rect_filled(egui::Rect::from_min_size(bar.min + egui::vec2(offset, 0.0),
                        egui::vec2(segment, 4.0)), 2.0, color);

                    #[cfg(windows)]
                    if let Some(cancel) = &installer.cancel {
                        if package_button(ui, "Cancel", egui::vec2(0.0, 26.0), palette.danger_subtle, palette.danger, true)
                            .on_hover_text("Ask WinGet to cancel this job").clicked()
                        {
                            let _ = cancel.send(());
                            installer.cancel = None;
                        }
                    } else if !job.remove && job.manager == Manager::Winget {
                        ui.add(egui::Label::new(minor_text(ui, "Cancellation requested. Waiting for WinGet.", palette)).truncate());
                    }
                    if let (Some(control), Some(phase)) = (&installer.download_control, phase) {
                        ui.horizontal(|ui| {
                            if phase == Downloading && package_button(ui, "Pause", egui::vec2(0.0, 26.0),
                                palette.bg_button, palette.text_primary, true)
                                .on_hover_text("Stop this download and keep the package cache for Resume").clicked()
                            {
                                control.transition(Downloading, Pausing);
                            }
                            if phase == Paused && package_button(ui, format!("{}  Resume", crate::lucide::PLAY),
                                egui::vec2(0.0, 26.0), palette.bg_button, palette.text_primary, true)
                                .on_hover_text("Restart using cached packages. A partial file may restart.").clicked()
                            {
                                control.transition(Paused, Downloading);
                            }
                            if matches!(phase, Downloading | Paused | Pausing)
                                && package_button(ui, "Cancel", egui::vec2(0.0, 26.0), palette.danger_subtle, palette.danger, true).clicked()
                            {
                                control.transition(phase, Cancelling);
                            }
                        });
                    }
                });
            }
            if installer.jobs.active.is_none() && installer.jobs.queued.is_empty() {
                ui.centered_and_justified(|ui| ui.label(minor_text(ui, "No packages in the queue.", palette)));
            }
            let mut remove = None;
            for (index, job) in installer.jobs.queued.iter().enumerate() {
                ui.push_id(job.job_id, |ui| item_card(ui, inner.width(), palette, |ui| {
                    ui.horizontal(|ui| {
                        let status = if installer.paused { "Paused" } else if job.remove { "Queued uninstall" } else { "Queued" };
                        let width = (ui.available_width() - 32.0).max(0.0);
                        ui.allocate_ui_with_layout(egui::vec2(width, 30.0), top_down, |ui| {
                            ui.set_width(width);
                            ui.add(egui::Label::new(package_text(ui, &job.package).strong()).truncate()).on_hover_text(&job.package);
                            state_chip(ui, status, if installer.paused { palette.warning } else { palette.text_muted });
                        });
                        if package_button(ui, crate::lucide::X, egui::vec2(24.0, 24.0),
                            egui::Color32::TRANSPARENT, palette.text_muted, true)
                            .on_hover_text("Remove from queue").clicked()
                        {
                            remove = Some(index);
                        }
                    });
                }));
            }
            if let Some(index) = remove {
                installer.jobs.queued.remove(index);
            }
        }
    });
    if queue_buttons {
        let footer = egui::Rect::from_min_max(egui::pos2(inner.left(), inner.bottom() - 26.0), inner.max);
        let mut ui = section(&mut ui, footer, "queue_actions", egui::Layout::left_to_right(egui::Align::Center));
        let (icon, label) = if installer.paused { (crate::lucide::PLAY, "Resume queue") } else { (crate::lucide::PAUSE, "Pause queue") };
        if package_button(&mut ui, format!("{icon} {label}"), egui::vec2(0.0, 26.0), palette.bg_button, palette.text_primary,
            installer.paused || !installer.jobs.queued.is_empty()).clicked()
        {
            installer.paused = !installer.paused;
        }
        if package_button(&mut ui, format!("{} Clear queue", crate::lucide::X), egui::vec2(0.0, 26.0), palette.bg_button,
            palette.text_primary, !installer.jobs.queued.is_empty()).clicked()
        {
            installer.jobs.queued.clear();
        }
    }
}

struct PackageLayout {
    dialog: egui::Rect,
    left: egui::Rect,
    results: egui::Rect,
    actions: egui::Rect,
    manager: egui::Rect,
}

fn package_layout(screen: egui::Rect, remote: bool) -> PackageLayout {
    let width = (screen.width() - 32.0).clamp(240.0, 1020.0);
    let stacked = width < 720.0;
    let size = egui::vec2(width, (screen.height() - 32.0).clamp(296.0, if stacked { 640.0 } else { 500.0 }));
    let dialog = egui::Rect::from_center_size(screen.center(), size);
    let pad = if size.x < 500.0 { 12.0 } else { 16.0 };
    let top = dialog.top() + 56.0;
    let bottom = dialog.bottom() - 16.0;
    let mut left = egui::Rect::from_min_max(
        egui::pos2(dialog.left() + pad, top), egui::pos2(dialog.right() - pad, bottom));
    let manager = if stacked {
        let panel_height = ((bottom - top) * 0.35).clamp(88.0, 210.0);
        let panel = egui::Rect::from_min_max(egui::pos2(left.left(), bottom - panel_height), left.max);
        left.max.y = panel.top() - 8.0;
        panel
    } else {
        let panel = egui::Rect::from_min_max(egui::pos2(left.right() - 250.0, top), left.max);
        left.max.x = panel.left() - 16.0;
        panel
    };
    let actions = egui::Rect::from_min_max(egui::pos2(left.left(), left.bottom() - 29.0), left.max);
    let results = egui::Rect::from_min_max(
        left.min + egui::vec2(0.0, if remote { 66.0 } else { 40.0 }),
        egui::pos2(left.right(), actions.top() - 10.0));
    PackageLayout { dialog, left, results, actions, manager }
}

fn result_status(installer: &PackageInstaller, manager: Manager, package: &str, palette: &Palette) -> Option<(&'static str, egui::Color32)> {
    if installer.jobs.active.as_ref().is_some_and(|job| job.manager == manager && job.package == package && !job.remove) {
        return match installer.download_control.as_ref().map(|control| control.phase()) {
            Some(DownloadPhase::Paused) => Some(("Download paused", palette.warning)),
            Some(DownloadPhase::Downloading) => Some(("Downloading", palette.accent)),
            _ => None,
        };
    }
    installer.jobs.completed.iter().find(|(job, success, _)| {
        *success && job.manager == manager && job.package == package
    }).filter(|(job, _, _)| !job.remove).map(|_| ("Installed", palette.success))
}

fn render_confirmation(ui: &mut egui::Ui, dialog: egui::Rect, installer: &mut PackageInstaller, palette: &Palette, host_name: Option<&str>) {
    let Some(mut confirmation) = installer.confirmation.take() else { return };
    if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        return;
    }
    let (title, action, ready, fill, text, height) = match &mut confirmation {
        Confirmation::Remove(job) => ("Uninstall package?", "Uninstall", !installer.jobs.contains(&job.package),
            palette.danger_subtle, palette.danger, 146.0),
        Confirmation::Install { packages, checked, sizes, .. } => {
            while *checked < packages.len() {
                match sizes.try_recv() {
                    Ok(size) => {
                        packages[*checked].1 = size;
                        *checked += 1;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => *checked = packages.len(),
                }
            }
            ("Download and install?", "Install", *checked == packages.len() &&
                packages.iter().any(|(id, _)| !installer.jobs.contains(id)),
                palette.accent, palette.accent_text, (146.0 + 25.0 * packages.len() as f32).min(320.0))
        }
    };
    let rect = egui::Rect::from_center_size(dialog.center(),
        egui::vec2((dialog.width() - 24.0).min(460.0), height.min(dialog.height() - 24.0)));
    ui.painter().rect_filled(rect, 14.0, palette.bg_card);
    ui.painter().rect_stroke(rect, 14.0, egui::Stroke::new(1.0_f32, palette.bg_button));
    let inner = rect.shrink(14.0);
    let top_down = egui::Layout::top_down(egui::Align::Min);
    let mut content = section(ui, inner, "confirmation", top_down);
    content.label(package_text(&content, title).strong());
    match &confirmation {
        Confirmation::Remove(job) => {
            let label = format!("Remove {} from {}?", job.package, host_name.unwrap_or("this computer"));
            content.add(egui::Label::new(label).wrap());
        }
        Confirmation::Install { packages, checked, .. } => {
            content.add(egui::Label::new(minor_text(&content, "Package download sizes before dependencies or cache savings.", palette)).wrap());
            let max_height = (inner.bottom() - content.cursor().top() - 38.0).max(0.0);
            egui::ScrollArea::vertical().max_height(max_height).show(&mut content, |ui| {
                for (index, (id, size)) in packages.iter().enumerate() {
                    let size = size.as_deref().unwrap_or(if index < *checked { "Size unavailable" } else { "Checking size…" });
                    ui.horizontal(|ui| {
                        ui.label(package_text(ui, size).strong());
                        ui.add(egui::Label::new(minor_text(ui, id, palette)).truncate()).on_hover_text(id);
                    });
                }
            });
        }
    }
    let footer = egui::Rect::from_min_max(egui::pos2(inner.left(), inner.bottom() - 28.0), inner.max);
    let mut buttons = section(ui, footer, "confirmation_actions", egui::Layout::right_to_left(egui::Align::Center));
    if package_button(&mut buttons, action, egui::vec2(76.0, 28.0), fill, text, ready).clicked() {
        match confirmation {
            Confirmation::Remove(job) => installer.jobs.enqueue(job.package, job.manager, true),
            Confirmation::Install { manager, packages, .. } => {
                for (id, _) in packages {
                    if !installer.jobs.contains(&id) {
                        installer.selected.remove(&id);
                        installer.jobs.enqueue(id, manager, false);
                    }
                }
            }
        }
        installer.completed_tab = false;
    } else if !package_button(&mut buttons, "Cancel", egui::vec2(66.0, 28.0),
        palette.bg_button, palette.text_primary, true).clicked()
    {
        installer.confirmation = Some(confirmation);
    }
}

fn capture_confirmation_backdrop(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let viewport = ctx.viewport_id();
    let screenshot = ctx.input(|input| input.events.iter().find_map(|event| match event {
        egui::Event::Screenshot { viewport_id, image } if *viewport_id == viewport => Some(image.clone()),
        _ => None,
    }))?;
    let [width, height] = screenshot.size;
    if width == 0 || height == 0 {
        return None;
    }
    // Blur a downsampled copy of the window in memory and discard it when the prompt closes.
    let step = 2;
    let reduced = image::RgbImage::from_fn(width.div_ceil(step) as u32, height.div_ceil(step) as u32, |x, y| {
        let pixel = screenshot.pixels[y as usize * step * width + x as usize * step];
        image::Rgb([pixel.r(), pixel.g(), pixel.b()])
    });
    let blurred = image::imageops::blur(&reduced, 1.25);
    let image = egui::ColorImage::from_rgb([blurred.width() as usize, blurred.height() as usize], blurred.as_raw());
    Some(ctx.load_texture("package_confirmation_blur", image, egui::TextureOptions::LINEAR))
}

pub(super) fn render(state: &mut AppsManagerState, ctx: &egui::Context, palette: &crate::theme::ThemePalette) {
    let installer = &mut state.package_installer;
    if let Some(probe) = &installer.probe {
        match probe.try_recv() {
            Ok(Ok(manager)) => { installer.manager = Some(manager); installer.probe = None; installer.message.clear(); }
            Ok(Err(error)) => { installer.message = error; installer.probe = None; }
            Err(mpsc::TryRecvError::Disconnected) => { installer.message = "Could not detect the remote package manager.".into(); installer.probe = None; }
            Err(mpsc::TryRecvError::Empty) => { ctx.request_repaint_after(std::time::Duration::from_millis(150)); }
        }
    }
    if let Some(rx) = &installer.search {
        match rx.try_recv() {
            Ok(results) => {
                match results {
                    Ok(rows) if rows.is_empty() => installer.message = "No packages found.".into(),
                    Ok(rows) => installer.results = rows,
                    Err(error) => installer.message = error,
                }
                installer.search = None;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                installer.message = "Package search stopped unexpectedly.".into();
                installer.search = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
    if !installer.open {
        return;
    }
    let mut pending_sizes = 0;
    for size in installer.package_sizes.values_mut() {
        if let PackageSize::Pending(rx) = size {
            match rx.try_recv() {
                Ok(result) => *size = PackageSize::Ready(result),
                Err(mpsc::TryRecvError::Disconnected) => *size = PackageSize::Ready(None),
                Err(mpsc::TryRecvError::Empty) => pending_sizes += 1,
            }
        }
    }
    let confirmation_open = installer.confirmation.is_some();
    if confirmation_open {
        if installer.confirmation_backdrop.is_none() {
            installer.confirmation_backdrop = capture_confirmation_backdrop(ctx);
        }
    } else {
        installer.confirmation_backdrop = None;
    }
    let host_name = state.remote_host.as_ref().map(|host| host.name.as_str());
    let id = egui::Id::new(("apps_package_installer", state.remote_host.as_ref().map(|host| (&host.id, &host.host, host.port))));
    crate::modals::modal_backdrop(ctx, id);
    let layout = package_layout(ctx.screen_rect(), state.remote_host.is_some());
    let mut colors = palette.clone();
    if colors.bg_card == egui::Color32::from_rgb(22, 25, 34) {
        colors.text_secondary = egui::Color32::from_rgb(205, 209, 217);
        colors.text_muted = egui::Color32::from_rgb(154, 160, 176);
        colors.success = egui::Color32::from_rgb(79, 209, 161);
        colors.warning = egui::Color32::from_rgb(242, 180, 91);
        colors.danger = egui::Color32::from_rgb(245, 138, 149);
        colors.danger_subtle = egui::Color32::from_rgb(42, 29, 39);
    }
    let palette = &colors;
    let latest_output = state.task_logs.iter().rev()
        .map(|line| line.trim())
        .find(|line| !line.is_empty());
    let top_down = egui::Layout::top_down(egui::Align::Min);
    let centered_row = egui::Layout::left_to_right(egui::Align::Center);
    egui::Area::new(id.with("panel"))
        .order(egui::Order::Foreground)
        .fixed_pos(layout.dialog.min)
        .movable(false)
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            crate::remote_desktop::ui_kit::apply_text_styles(ui);
            ui.style_mut().interaction.selectable_labels = false;
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
            ui.spacing_mut().button_padding = egui::vec2(9.0, 4.0);
            let (dialog, _) = ui.allocate_exact_size(layout.dialog.size(), egui::Sense::hover());
            if let Some(backdrop) = &installer.confirmation_backdrop {
                let screen = ctx.screen_rect();
                ui.set_clip_rect(screen);
                ui.painter().image(backdrop.id(), screen, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                render_confirmation(ui, dialog, installer, palette, host_name);
                return;
            }
            ui.set_clip_rect(ui.clip_rect().intersect(dialog));
            ui.painter().rect_filled(dialog, 16.0, palette.bg_card);
            let mut body = section(ui, dialog, "body", top_down);
            if confirmation_open {
                body.disable();
            }
            let panel_ui = ui;
            let ui = &mut body;

            let header = egui::Rect::from_min_max(
                egui::pos2(layout.left.left(), dialog.top()), egui::pos2(dialog.right() - 16.0, dialog.top() + 48.0));
            let mut close_ui = section(ui, header, "close", egui::Layout::right_to_left(egui::Align::Center));
            let close = package_button(&mut close_ui, crate::lucide::X, egui::vec2(28.0, 28.0),
                egui::Color32::TRANSPARENT, palette.text_muted, true).on_hover_text("Close");
            if close.clicked() {
                installer.open = false;
            }
            let mut title_rect = header;
            title_rect.max.x = close.rect.left() - 8.0;
            let mut header_ui = section(ui, title_rect, "header", centered_row);
            header_ui.label(package_text(&header_ui, crate::lucide::PACKAGE).size(14.0).color(palette.accent));
            let title = state.remote_host.as_ref().map_or_else(|| "Install packages".to_owned(), |host| format!("Install on {}", host.name));
            let title_size = egui::TextStyle::Body.resolve(header_ui.style()).size + 3.0;
            header_ui.add(egui::Label::new(package_text(&header_ui, title).size(title_size).strong()).truncate());

            if let Some(manager) = installer.manager {
                let tools = egui::Rect::from_min_size(layout.left.min, egui::vec2(layout.left.width(), 29.0));
                let chip_width = if tools.width() < 340.0 { 58.0 } else { 68.0 };
                let search_width = if tools.width() < 340.0 { 60.0 } else { 84.0 };
                let chip = egui::Rect::from_min_size(tools.min, egui::vec2(chip_width, 29.0));
                ui.painter().rect_filled(chip, 10.0, palette.bg_subtle);
                let mut chip_ui = section(ui, chip.shrink2(egui::vec2(8.0, 0.0)), "provider", centered_row);
                chip_ui.spacing_mut().item_spacing.x = 4.0;
                chip_ui.label(package_text(&chip_ui, crate::lucide::PACKAGE).color(palette.accent));
                chip_ui.add(egui::Label::new(package_text(&chip_ui, manager.label()).strong()).truncate());
                let search_rect = egui::Rect::from_min_max(egui::pos2(tools.right() - search_width, tools.top()), tools.max);
                let input = egui::Rect::from_min_max(egui::pos2(chip.right() + 8.0, tools.top()),
                    egui::pos2(search_rect.left() - 8.0, tools.bottom()));
                ui.painter().rect_filled(input, 10.0, palette.bg_input);
                let mut input_ui = section(ui, input.shrink2(egui::vec2(12.0, 0.0)), "search_input", centered_row);
                input_ui.label(package_text(&input_ui, crate::lucide::SEARCH).color(palette.text_muted));
                let hint = minor_text(&input_ui, "Search by package name", palette);
                let search = input_ui.add_sized([input_ui.available_width().max(0.0), 29.0],
                    egui::TextEdit::singleline(&mut installer.query).font(egui::TextStyle::Body).frame(false)
                        .margin(egui::Margin::ZERO).vertical_align(egui::Align::Center).hint_text(hint));
                if search.has_focus() {
                    ui.painter().rect_stroke(input.shrink(1.0), 10.0, egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(53, 132, 228)));
                }
                if search.changed() {
                    installer.results.clear();
                    installer.selected.clear();
                    installer.message.clear();
                    installer.search = None;
                }
                let query = installer.query.trim();
                let enabled = !query.is_empty() && !query.starts_with('-') && installer.search.is_none();
                let submit = search.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                let mut search_ui = section(ui, search_rect, "submit_search", centered_row);
                if package_button(&mut search_ui, "Search", search_rect.size(), palette.accent, palette.accent_text, enabled).clicked()
                    || (enabled && submit)
                {
                    let (tx, rx) = mpsc::channel();
                    installer.search = Some(rx);
                    installer.results.clear();
                    installer.selected.clear();
                    installer.message.clear();
                    let query = query.to_owned();
                    let ctx = ctx.clone();
                    let host = state.remote_host.clone();
                    launcher_core::runtime_work::spawn(move || {
                        let _ = tx.send(search_packages(manager, &query, host.as_ref()));
                        ctx.request_repaint();
                    });
                }
                if state.remote_host.is_some() {
                    let password_rect = egui::Rect::from_min_size(tools.left_bottom() + egui::vec2(0.0, 6.0),
                        egui::vec2(layout.left.width().min(230.0), 26.0));
                    ui.painter().rect_filled(password_rect, 9.0, palette.bg_input);
                    let mut password_ui = section(ui, password_rect.shrink2(egui::vec2(10.0, 0.0)), "sudo_password", centered_row);
                    let response = password_ui.add_sized([password_ui.available_width(), 26.0],
                        egui::TextEdit::singleline(&mut installer.sudo_password).font(egui::TextStyle::Body).password(true).char_limit(256)
                            .frame(false).margin(egui::Margin::ZERO).vertical_align(egui::Align::Center)
                            .hint_text(minor_text(&password_ui, "Remote sudo password", palette)))
                        .on_hover_text("Optional for root or passwordless sudo. Used only for this SSH host.");
                    if response.has_focus() {
                        ui.painter().rect_stroke(password_rect.shrink(1.0), 9.0,
                            egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(53, 132, 228)));
                    }
                }

                ui.painter().rect_filled(layout.results, 14.0, palette.bg_subtle);
                let content = layout.results.shrink(12.0);
                let row_width = (content.width() - 8.0).max(0.0);
                let mut results_ui = section(ui, content, "results", top_down);
                result_columns(&mut results_ui, row_width,
                    ["Name", "Package ID", "Version", if state.remote_host.is_none() && cfg!(windows) { "Match" } else { "Details" }, "Size"],
                    None, false, false, None, id.with("columns"), palette);
                let list_min = egui::pos2(content.left(), results_ui.cursor().top().min(content.bottom()));
                let list_max = egui::pos2(content.right(), (content.bottom() - 21.0).max(list_min.y));
                let list = egui::Rect::from_min_max(list_min, list_max);
                if installer.search.is_some() || installer.results.is_empty() {
                    let mut empty = section(&mut results_ui, list, "results_message", egui::Layout::centered_and_justified(egui::Direction::TopDown));
                    let text = if installer.search.is_some() { "Searching packages…" }
                        else if installer.message.is_empty() { "Search to find packages." } else { &installer.message };
                    empty.add(egui::Label::new(minor_text(&empty, text, palette)).truncate()).on_hover_text(text);
                } else {
                    let mut rows = section(&mut results_ui, list, "result_rows", top_down);
                    rows.spacing_mut().item_spacing.y = 0.0;
                    package_scroll(&mut rows, list.height(), "package_results", |ui| {
                        for package in &installer.results {
                            let row = egui::Rect::from_min_size(ui.next_widget_position(), egui::vec2(row_width, 40.0));
                            if !confirmation_open && pending_sizes < 3 && ui.is_rect_visible(row)
                                && !installer.package_sizes.contains_key(&package.id)
                            {
                                let (tx, rx) = mpsc::channel();
                                installer.package_sizes.insert(package.id.clone(), PackageSize::Pending(rx));
                                pending_sizes += 1;
                                let id = package.id.clone();
                                let host = state.remote_host.clone();
                                let ctx = ctx.clone();
                                launcher_core::runtime_work::spawn(move || {
                                    let _ = tx.send(package_download_size(manager, &id, host.as_ref()));
                                    ctx.request_repaint();
                                });
                            }
                            let size = match installer.package_sizes.get(&package.id) {
                                Some(PackageSize::Ready(Some(size))) => size.as_str(),
                                Some(PackageSize::Ready(None)) => "",
                                _ => "…",
                            };
                            let icon = state.apps.iter().enumerate()
                                .find(|(index, app)| app.id.eq_ignore_ascii_case(&package.id) && state.icons.contains_key(index))
                                .and_then(|(index, _)| state.icons.get(&index));
                            let status = result_status(installer, manager, &package.id, palette);
                            if result_columns(ui, row_width, [&package.name, &package.id, &package.version, &package.detail, size],
                                icon, true, installer.selected.contains(&package.id), status, id.with(("row", &package.id)), palette)
                                && !installer.selected.remove(&package.id)
                            {
                                installer.selected.insert(package.id.clone());
                            }
                        }
                    });
                }
                let count = installer.results.len();
                let count_rect = egui::Rect::from_min_max(egui::pos2(content.left() + 8.0, content.bottom() - 16.0), content.max);
                let mut count_ui = section(&mut results_ui, count_rect, "result_count", centered_row);
                count_ui.label(minor_text(&count_ui, format!("{count} result{}", if count == 1 { "" } else { "s" }), palette));

                let packages: Vec<_> = installer.results.iter()
                    .filter(|package| installer.selected.contains(&package.id) && !installer.jobs.contains(&package.id))
                    .collect();
                let caption = match packages.as_slice() {
                    [] => "Select packages to install".to_owned(),
                    [package] => package.id.clone(),
                    _ => format!("{} packages selected", packages.len()),
                };
                let mut action_ui = section(ui, layout.actions, "install_actions", egui::Layout::right_to_left(egui::Align::Center));
                let install = package_button(&mut action_ui, format!("{}  Download and install", crate::lucide::DOWNLOAD),
                    egui::vec2(166.0, 29.0), palette.accent, palette.accent_text, !packages.is_empty());
                if install.clicked() {
                    let ids = packages.iter().map(|package| package.id.clone()).collect();
                    installer.confirm_install(manager, ids, state.remote_host.clone(), ctx);
                }
                let mut caption_rect = layout.actions;
                caption_rect.max.x = install.rect.left() - 8.0;
                if caption_rect.width() > 0.0 {
                    let mut caption_ui = section(ui, caption_rect, "selection_caption", centered_row);
                    caption_ui.add(egui::Label::new(minor_text(&caption_ui, &caption, palette)).truncate()).on_hover_text(caption);
                }
            } else {
                let mut message = section(ui, layout.left, "detected_provider", egui::Layout::centered_and_justified(egui::Direction::TopDown));
                let text = if installer.probe.is_some() { "Detecting remote package manager…" }
                    else if !installer.message.is_empty() { &installer.message }
                    else { "No supported package manager found." };
                message.add(egui::Label::new(minor_text(&message, text, palette)).truncate()).on_hover_text(text);
            }
            download_panel(ui, installer, latest_output, layout.manager, palette);
            if confirmation_open {
                render_confirmation(panel_ui, dialog, installer, palette, host_name);
            } else if installer.confirmation.is_some() {
                if let Some(focused) = ctx.memory(|memory| memory.focused()) {
                    ctx.memory_mut(|memory| memory.surrender_focus(focused));
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
                ctx.request_repaint();
            }
        });
    start_next(state, ctx);
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloaded_packages_round_trip_through_settings() {
        let mut installer = PackageInstaller::default();
        installer.jobs.restore_install("7zip.x86_64".into(), Manager::Dnf("dnf5"));
        let mut config = crate::config::ConfigFile::default();
        config.package_downloads.insert("local".into(), installer.downloads());
        let mut restored: crate::config::ConfigFile = serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        let mut installer = PackageInstaller::default();
        installer.restore_downloads(restored.package_downloads.remove("local").unwrap());
        let (job, success, _) = &installer.jobs.completed[0];
        assert!(job.manager == Manager::Dnf("dnf5") && *success);
        assert_eq!(job.package, "7zip.x86_64");
        let old: crate::config::ConfigFile = serde_json::from_str(r#"{"servers":[]}"#).unwrap();
        assert!(old.package_downloads.is_empty());
    }

    #[test]
    fn package_dialog_keeps_both_panels_visible() {
        for viewport in [egui::vec2(1366.0, 768.0), egui::vec2(1024.0, 600.0), egui::vec2(780.0, 520.0), egui::vec2(600.0, 460.0)] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, viewport);
            for remote in [false, true] {
                let layout = package_layout(screen, remote);
                assert!(layout.dialog.contains_rect(layout.manager));
                assert!(layout.dialog.contains_rect(layout.left));
                assert!(layout.results.is_positive());
                assert_eq!(layout.results.right(), layout.actions.right());
                assert_eq!(layout.results.bottom() + 10.0, layout.actions.top());
                if layout.dialog.width() >= 720.0 {
                    assert_eq!(layout.left.right() + 16.0, layout.manager.left());
                    assert_eq!(layout.left.top(), layout.manager.top());
                    assert_eq!(layout.manager.width(), 250.0);
                } else {
                    assert_eq!(layout.left.bottom() + 8.0, layout.manager.top());
                    assert_eq!(layout.left.width(), layout.manager.width());
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn download_control_follows_optional_sudo_line() {
        let fixture = "  synthetic ' password  ";
        let host: crate::config::SshRemoteHost = serde_json::from_str(
            r#"{"id":"test","name":"Fixture","host":"example.invalid"}"#,
        ).unwrap();
        let context = egui::Context::default();
        for secret in [None, Some(fixture)] {
            let control = Arc::new(DownloadControl::new());
            control.transition(DownloadPhase::Downloading, DownloadPhase::Cancelling);
            let mut dummy = Command::new("/bin/sh");
            dummy.arg("-c").arg(if secret.is_some() {
                r#"IFS= read -r first && [ "$first" = "  synthetic ' password  " ] &&
                   IFS= read -r control && [ "$control" = cancel ]"#
            } else {
                r#"IFS= read -r control && [ "$control" = cancel ]"#
            });
            let (tx, _) = mpsc::channel();
            assert!(download_packages(dummy, Some(&host), secret, &control, &tx, &context).unwrap());
        }
        let control = Arc::new(DownloadControl::new());
        let (tx, _) = mpsc::channel();
        let error = download_packages(Command::new("/nonexistent"), Some(&host),
            Some("invalid\0line"), &control, &tx, &context).unwrap_err();
        assert!(error.contains("single-line password"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pause_and_cancel_cannot_cross_into_package_application() {
        use DownloadPhase::*;
        let control = DownloadControl::new();
        control.transition(Downloading, Pausing);
        assert!(control.end_attempt() == Paused);
        control.transition(Paused, Downloading);
        assert!(control.wait_until_resumed());
        control.transition(Downloading, Pausing);
        control.transition(Pausing, Cancelling);
        assert!(control.end_attempt() == Cancelling);
        assert!(!control.wait_until_resumed());
        let control = DownloadControl::new();
        assert!(control.end_attempt() == Applying);
        control.transition(Downloading, Pausing);
        assert!(control.phase() == Applying);
    }

    #[cfg(windows)]
    #[test]
    fn winget_row_uses_fixed_columns() {
        let row = package_row(Manager::Winget, "VLC media player    VideoLAN.VLC 3.0.24  Tag: media", &[20, 33, 41]).unwrap();
        assert_eq!(row.id, "VideoLAN.VLC");
        assert_eq!(row.version, "3.0.24");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_rows_keep_the_installable_package_name() {
        assert_eq!(package_row(Manager::Apt, "curl - transfer data", &[]).unwrap().id, "curl");
        assert_eq!(package_row(Manager::Dnf("dnf"), "curl.x86_64 : transfer data", &[]).unwrap().id, "curl.x86_64");
        let dnf5 = package_row(Manager::Dnf("dnf"), " curl.x86_64\tTransfer data: via HTTP", &[]).unwrap();
        assert_eq!(dnf5.id, "curl.x86_64");
        assert_eq!(dnf5.detail, "Transfer data: via HTTP");
        assert_eq!(package_row(Manager::Pacman, "extra/curl 8.0-1", &[]).unwrap().id, "curl");
    }

    #[test]
    fn install_accepts_package_ids_but_rejects_options_and_paths() {
        assert!(valid_package("VideoLAN.VLC"));
        assert!(valid_package("libstdc++6"));
        for input in ["", "--help", "../file", "a b", "a*", "a=1"] {
            assert!(!valid_package(input));
        }
    }
}

