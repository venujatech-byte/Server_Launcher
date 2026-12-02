use super::actions::stream_command_status;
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
use std::collections::HashSet;
use std::{process::{Command, Stdio}, sync::mpsc, thread};

#[derive(Default)]
pub(super) struct PackageInstaller {
    pub(super) open: bool,
    query: String,
    manager: Option<Manager>,
    show_downloads: bool,
    completed_tab: bool,
    paused: bool,
    #[cfg(windows)]
    cancel: Option<mpsc::Sender<()>>,
    pub(super) sudo_password: String,
    probe: Option<mpsc::Receiver<Result<Manager, String>>>,
    download_control: Option<Arc<DownloadControl>>,
    confirm_remove: Option<PackageJob>,
    jobs: PackageJobs,
    selected: HashSet<String>,
    results: Vec<Package>,
    message: String,
    search: Option<mpsc::Receiver<Result<Vec<Package>, String>>>,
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
        crate::remote::ssh_probe_output(crate::remote::build_ssh_command(host, &script), std::time::Duration::from_secs(45))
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

impl PackageInstaller {
    pub(super) fn open(&mut self, host: Option<&crate::config::SshRemoteHost>) {
        if let Some(host) = host {
            self.open = true;
            if self.manager.is_none() && self.probe.is_none() {
                let host = host.clone();
                let (tx, rx) = mpsc::channel();
                self.probe = Some(rx);
                thread::spawn(move || { let _ = tx.send(super::remote::detect_manager(&host)); });
            }
            return;
        }
        let manager = Manager::detect();
        if self.manager != manager {
            self.manager = manager;
            self.results.clear();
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
    mut cmd: Command, password: Option<&str>, control: &Arc<DownloadControl>,
    tx: &mpsc::Sender<AppsEvent>, ctx: &egui::Context,
) -> Result<bool, String> {
    use std::io::Write;
    cmd.stdin(Stdio::piped());
    let password = password.filter(|password| !password.is_empty() && !password.contains(['\r', '\n'])).map(str::to_owned);
    let control = Arc::clone(control);
    let mut watcher = None;
    let (done, stopped) = mpsc::channel();
    let status = stream_command_status(&mut cmd, tx, ctx, |child| {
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
        let _ = watcher.join();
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
        let downloaded = download_packages(command(), password, &control, tx, ctx);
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
    thread::spawn(move || {
        let action = if remove { "Uninstalling" } else { "Installing" };
        let _ = tx.send(AppsEvent::TaskStarted { title: format!("{action} {package}") });
        ctx.request_repaint();
        let run = |mut cmd: Command| {
            super::actions::stream_command_output(cmd.stdin(Stdio::null()), &tx, &ctx)
                .map(|success| (success, false))
        };
        let result = if host.is_some() && password.contains(['\r', '\n']) {
            Err("The sudo password cannot contain a line break.".into())
        } else if let Some(host) = host {
            let apply = || super::remote::run_package(&host, manager, &package, remove, &password, &tx, &ctx)
                .map(|ok| (ok, false));
            if let Some(control) = download_control {
                super::remote::validate_install(&host, manager, &package).and_then(|()| {
                    run_download(
                        || super::remote::privileged_command(&host, &download_command(manager, &package), &password),
                        Some(&password), control, &tx, &ctx, apply,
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
                        None, control, &tx, &ctx, || run(install),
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

fn result_columns(
    ui: &mut egui::Ui,
    cells: [&str; 4],
    icon: Option<&egui::TextureHandle>,
    row: bool,
    selected: bool,
    id: egui::Id,
    palette: &crate::theme::ThemePalette,
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), if row { 28.0 } else { 24.0 }),
        egui::Sense::hover(),
    );
    let response = ui.interact(rect, id, if row { egui::Sense::click() } else { egui::Sense::hover() });
    if selected || response.hovered() || !row {
        ui.painter().rect_filled(rect, 6.0, if selected { palette.accent_subtle } else { palette.bg_card_hover });
    }
    if selected {
        ui.painter().rect_stroke(rect.shrink(0.5), 6.0, egui::Stroke::new(1.0_f32, palette.accent));
    }
    let width = (rect.width() - 16.0).max(0.0);
    let mut x = rect.left() + 8.0;
    for (index, (text, fraction)) in cells.into_iter().zip([0.32, 0.34, 0.13, 0.21]).enumerate() {
        let cell_width = width * fraction;
        let content_width = (cell_width - 8.0).max(0.0);
        let cell = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(content_width, rect.height()));
        {
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(cell).layout(egui::Layout::left_to_right(egui::Align::Center)));
            ui.set_clip_rect(ui.clip_rect().intersect(cell));
            if index == 0 {
                if row {
                    let (check, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    let stroke = egui::Stroke::new(1.0_f32, if selected { palette.accent } else { palette.text_muted });
                    ui.painter().rect_stroke(check, 3.0, stroke);
                    if selected {
                        ui.painter().line_segment([check.left_center() + egui::vec2(3.0, 0.0), check.center_bottom() - egui::vec2(1.0, 3.0)], stroke);
                        ui.painter().line_segment([check.center_bottom() - egui::vec2(1.0, 3.0), check.right_top() + egui::vec2(-3.0, 4.0)], stroke);
                    }
                }
                if let Some(icon) = icon {
                    ui.image((icon.id(), egui::vec2(15.0, 15.0)));
                } else {
                    ui.label(egui::RichText::new(crate::lucide::PACKAGE).color(palette.accent));
                }
            }
            let mut label = egui::RichText::new(if text.is_empty() { "—" } else { text })
                .size(11.5)
                .color(if row && index == 0 { palette.text_primary } else { palette.text_secondary });
            if !row || index == 0 {
                label = label.strong();
            }
            ui.add(egui::Label::new(label).truncate()).on_hover_text(text);
        }
        x += cell_width;
    }
    if row { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

fn download_panel(
    ui: &mut egui::Ui,
    installer: &mut PackageInstaller,
    latest_output: Option<&str>,
    max_height: f32,
    palette: &crate::theme::ThemePalette,
) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(format!("{}  Download manager", crate::lucide::DOWNLOAD)).strong().color(palette.accent));
        ui.add_space((ui.available_width() - 24.0).max(0.0));
        if ui.add_sized([22.0, 20.0], egui::Button::new(crate::lucide::X).frame(false)).on_hover_text("Hide download manager").clicked() {
            installer.show_downloads = false;
        }
    });
    ui.separator();
    ui.horizontal(|ui| {
        let active = installer.jobs.queued.len() + usize::from(installer.jobs.active.is_some());
        ui.selectable_value(&mut installer.completed_tab, false, format!("Active ({active})"));
        ui.selectable_value(&mut installer.completed_tab, true, format!("Completed ({})", installer.jobs.completed.len()));
    });
    if let Some(job) = installer.confirm_remove.clone() {
        ui.label(format!("Uninstall {}?", job.package));
        ui.horizontal(|ui| {
            if ui.button("Keep package").clicked() {
                installer.confirm_remove = None;
            }
            if ui.add_enabled(!installer.jobs.contains(&job.package), egui::Button::new(
                egui::RichText::new("Confirm uninstall").color(palette.danger),
            )).clicked() {
                installer.jobs.enqueue(job.package, job.manager, true);
                installer.confirm_remove = None;
                installer.completed_tab = false;
            }
        });
    }
    egui::ScrollArea::vertical().id_salt("package_download_queue").max_height(max_height).auto_shrink([false, false]).show(ui, |ui| {
        if installer.completed_tab {
            if installer.jobs.completed.is_empty() { ui.label("No completed installations."); }
            for (job, success, cancelled) in &installer.jobs.completed {
                let package = &job.package;
                ui.push_id(job.job_id, |ui| {
                    ui.horizontal(|ui| {
                        let status = match (*success, *cancelled, job.remove) {
                            (true, _, true) => "Uninstalled",
                            (true, _, false) => "Installed",
                            (_, true, _) => "Cancelled",
                            (_, _, true) => "Uninstall failed",
                            _ => "Install failed",
                        };
                        ui.label(egui::RichText::new(status).small().color(palette.text_muted));
                        ui.add_sized([80.0, 22.0], egui::Label::new(package).truncate())
                            .on_hover_text(package);
                        if *success && !job.remove
                            && ui.add_enabled(!installer.jobs.contains(package), egui::Button::new("Uninstall")).clicked()
                        {
                            installer.confirm_remove = Some(job.clone());
                        }
                    });
                });
            }
        } else {
            if let Some(job) = &installer.jobs.active {
                let package = &job.package;
                egui::Frame::none()
                    .fill(palette.bg_card)
                    .rounding(8.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            if !installer.download_control.as_ref().is_some_and(|control| control.phase() == DownloadPhase::Paused) {
                                ui.spinner();
                            }
                            ui.add(egui::Label::new(egui::RichText::new(package).strong()).truncate())
                                .on_hover_text(package);
                        });
                        if installer.download_control.is_none() {
                            ui.label(egui::RichText::new("Package manager running").small().color(palette.accent));
                        }
                        if let Some(output) = latest_output {
                            ui.add(egui::Label::new(egui::RichText::new(output).small()).truncate())
                                .on_hover_text(output);
                        }
                        #[cfg(windows)]
                        if let Some(cancel) = &installer.cancel {
                            if ui.button("Cancel").on_hover_text("Ask WinGet to cancel this job").clicked() {
                                let _ = cancel.send(());
                                installer.cancel = None;
                            }
                        } else if !job.remove && job.manager == Manager::Winget {
                            ui.label("Cancellation requested. Waiting for WinGet.");
                        }
                        if let Some(control) = &installer.download_control {
                            use DownloadPhase::*;
                            let phase = control.phase();
                            let status = match phase {
                                Downloading => "Downloading packages",
                                Pausing => "Pausing download…",
                                Paused => "Download paused",
                                Cancelling => "Cancelling download…",
                                Applying => "Applying packages…",
                            };
                            ui.label(egui::RichText::new(status).small().strong().color(palette.accent));
                            ui.horizontal(|ui| {
                                if phase == Downloading && ui.button("Pause").on_hover_text(
                                    "Stop this download and keep the package cache for Resume",
                                ).clicked() {
                                    control.transition(Downloading, Pausing);
                                }
                                if phase == Paused && ui.button("Resume").on_hover_text(
                                    "Restart using cached packages. A partial file may restart.",
                                ).clicked() {
                                    control.transition(Paused, Downloading);
                                }
                                if matches!(phase, Downloading | Paused | Pausing)
                                    && ui.button(egui::RichText::new("Cancel").color(palette.danger)).clicked()
                                {
                                    control.transition(phase, Cancelling);
                                }
                            });
                        }
                    });
            }
            if installer.jobs.active.is_none() && installer.jobs.queued.is_empty() { ui.label("No packages in the queue."); }
            let mut remove = None;
            for (index, job) in installer.jobs.queued.iter().enumerate() {
                let package = &job.package;
                ui.horizontal(|ui| {
                    let status = if installer.paused { "Paused" } else if job.remove { "Queued uninstall" } else { "Queued" };
                    ui.label(format!("{status}  {package}"));
                    if ui.button(crate::lucide::X).on_hover_text("Remove from queue").clicked() {
                        remove = Some(index);
                    }
                });
            }
            if let Some(index) = remove {
                installer.jobs.queued.remove(index);
            }
        }
    });
    if installer.completed_tab || (installer.jobs.queued.is_empty() && !installer.paused) {
        return;
    }
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        let (icon, control) = if installer.paused {
            (crate::lucide::PLAY, "Resume queue")
        } else {
            (crate::lucide::PAUSE, "Pause queue")
        };
        if ui.add_enabled(installer.paused || !installer.jobs.queued.is_empty(), egui::Button::new(format!("{icon} {control}"))).clicked() {
            installer.paused = !installer.paused;
        }
        if ui.add_enabled(!installer.jobs.queued.is_empty(), egui::Button::new(format!("{} Clear queue", crate::lucide::X))).clicked() {
            installer.jobs.queued.clear();
        }
    });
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
    let id = egui::Id::new(("apps_package_installer", state.remote_host.as_ref().map(|host| (&host.id, &host.host, host.port))));
    crate::modals::modal_backdrop(ctx, id);
    let screen = ctx.screen_rect();
    let side_panel = installer.show_downloads && screen.width() >= 840.0;
    let max_width = if side_panel { 830.0 } else { 600.0 };
    let width = (screen.width() - 48.0).clamp(230.0, max_width);
    let manager_width = 260.0;
    let search_width = if side_panel { width - manager_width - 6.0 } else { width };
    let manager_only = installer.show_downloads && !side_panel;
    let results_height = (screen.height() * 0.54 - 116.0).clamp(75.0, 250.0);
    let latest_output = state.task_logs.iter().rev()
        .map(|line| line.trim())
        .find(|line| !line.is_empty());
    egui::Area::new(id.with("panel"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .movable(false)
        .show(ctx, |ui| {
        egui::Frame::window(&ctx.style()).fill(palette.bg_card)
            .stroke(egui::Stroke::new(1.0_f32, palette.border)).rounding(12.0).inner_margin(12.0)
            .show(ui, |ui| {
            ui.set_width(width);
            ui.set_max_width(width);
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(crate::lucide::PACKAGE).size(17.0).color(palette.accent));
                let title = state.remote_host.as_ref().map_or_else(|| "Install packages".to_owned(), |host| format!("Install on {}", host.name));
                ui.label(egui::RichText::new(title).size(16.0).strong().color(palette.text_primary));
                ui.add_space((ui.available_width() - 58.0).max(0.0));
                if ui.selectable_label(installer.show_downloads, crate::lucide::DOWNLOAD).on_hover_text("Download manager").clicked() {
                    installer.show_downloads = !installer.show_downloads;
                }
                if ui.add_sized([22.0, 22.0], egui::Button::new(crate::lucide::X).frame(false)).on_hover_text("Close").clicked() {
                    installer.open = false;
                }
            });
            ui.separator();
            if manager_only {
                if ui.button("Back to packages").clicked() {
                    installer.show_downloads = false;
                }
                download_panel(ui, installer, latest_output, (results_height - 44.0).max(65.0), palette);
                return;
            }
            let Some(manager) = installer.manager else {
                if installer.probe.is_some() {
                    ui.spinner();
                    ui.label("Detecting remote package manager…");
                } else if !installer.message.is_empty() {
                    ui.label(&installer.message);
                } else {
                    ui.label("No supported package manager found.");
                }
                return;
            };
            ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
            ui.set_width(search_width);
            ui.set_max_width(search_width);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(manager.label()).color(palette.text_muted));
                if state.remote_host.is_some() {
                    ui.add(egui::TextEdit::singleline(&mut installer.sudo_password).password(true)
                        .desired_width(150.0).char_limit(256).hint_text("Remote sudo password"))
                        .on_hover_text("Optional for root or passwordless sudo. Used only for this SSH host.");
                }
            });
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 130.0).max(90.0);
                let search = ui.add(egui::TextEdit::singleline(&mut installer.query)
                    .desired_width(width).hint_text("Search by package name"));
                if search.changed() {
                    installer.results.clear();
                    installer.selected.clear();
                    installer.message.clear();
                    installer.search = None;
                }
                let query = installer.query.trim();
                let enabled = !query.is_empty() && !query.starts_with('-') && installer.search.is_none();
                let submit = search.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                let button = egui::Button::new(format!("{}  Search", crate::lucide::SEARCH))
                    .fill(palette.accent_subtle);
                if ui.add_enabled(enabled, button).clicked() || (enabled && submit) {
                    let (tx, rx) = mpsc::channel();
                    installer.search = Some(rx);
                    installer.results.clear();
                    installer.selected.clear();
                    installer.message.clear();
                    let query = query.to_owned();
                    let ctx = ctx.clone();
                    let host = state.remote_host.clone();
                    thread::spawn(move || {
                        let _ = tx.send(search_packages(manager, &query, host.as_ref()));
                        ctx.request_repaint();
                    });
                }
            });
            ui.add_space(6.0);
            egui::Frame::none().fill(palette.bg_input).rounding(8.0)
                .inner_margin(8.0).show(ui, |ui| {
                    result_columns(
                        ui,
                        ["Name", "Package ID", "Version", if cfg!(windows) { "Match" } else { "Details" }],
                        None, false, false, id.with("columns"), palette,
                    );
                    ui.separator();
                    egui::ScrollArea::vertical().id_salt("package_results")
                        .max_height(results_height).auto_shrink([false, false])
                        .show(ui, |ui| {
                        if installer.search.is_some() {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Searching packages…");
                            });
                        } else if installer.results.is_empty() {
                            let text = if installer.message.is_empty() { "Search to find packages." } else { &installer.message };
                            ui.label(egui::RichText::new(text).color(palette.text_muted));
                        }
                        for package in &installer.results {
                            let icon = state.apps.iter().enumerate()
                                .find(|(app_index, app)| app.id.eq_ignore_ascii_case(&package.id) && state.icons.contains_key(app_index))
                                .and_then(|(app_index, _)| state.icons.get(&app_index));
                            if result_columns(
                                ui, [&package.name, &package.id, &package.version, &package.detail],
                                icon, true, installer.selected.contains(&package.id), id.with(("row", &package.id)), palette,
                            ).clicked() && !installer.selected.remove(&package.id) {
                                installer.selected.insert(package.id.clone());
                            }
                        }
                    });
                });
            ui.add_space(6.0);
            let packages: Vec<_> = installer.results.iter()
                .filter(|package| installer.selected.contains(&package.id) && !installer.jobs.contains(&package.id))
                .collect();
            ui.horizontal(|ui| {
                let caption = match packages.as_slice() {
                    [] => "Select packages to install".to_owned(),
                    [package] => package.id.clone(),
                    _ => format!("{} packages selected", packages.len()),
                };
                let caption_width = (ui.available_width() - 186.0).max(0.0);
                ui.add_sized([caption_width, 24.0], egui::Label::new(
                    egui::RichText::new(&caption).color(palette.text_secondary),
                ).truncate()).on_hover_text(caption);
                let button = egui::Button::new(egui::RichText::new(format!(
                    "{}  Download and install", crate::lucide::DOWNLOAD
                )).color(palette.accent_text)).fill(palette.accent).rounding(8.0);
                if ui.add_enabled(!packages.is_empty(), button).clicked() {
                    for package in &packages {
                        installer.jobs.enqueue(package.id.clone(), manager, false);
                    }
                    installer.selected.clear();
                    installer.show_downloads = true;
                    installer.completed_tab = false;
                }
            });
            });
            if side_panel {
                ui.vertical(|ui| {
                    ui.set_width(manager_width);
                    ui.set_max_width(manager_width);
                    egui::Frame::none().fill(palette.bg_input)
                        .stroke(egui::Stroke::new(1.0_f32, palette.border))
                        .rounding(10.0).inner_margin(10.0)
                        .show(ui, |ui| download_panel(ui, installer, latest_output, (results_height - 44.0).max(65.0), palette));
                });
            }
            });
            });
        });
    start_next(state, ctx);
}
#[cfg(test)]
mod tests {
    use super::*;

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

