use super::{actions::stream_command_output, model::AppsEvent, AppsManagerState};
use eframe::egui;
use std::{process::{Command, Stdio}, sync::mpsc, thread};

#[derive(Default)]
pub(super) struct PackageInstaller {
    pub(super) open: bool,
    query: String,
    package: String,
    results: String,
    search: Option<mpsc::Receiver<String>>,
}

#[derive(Clone, Copy)]
enum Manager {
    #[cfg(windows)]
    Winget,
    #[cfg(target_os = "linux")]
    Apt,
    #[cfg(target_os = "linux")]
    Dnf,
    #[cfg(target_os = "linux")]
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
            if exists("dnf") {
                return Some(Self::Dnf);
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
            #[cfg(target_os = "linux")]
            Self::Apt => "APT",
            #[cfg(target_os = "linux")]
            Self::Dnf => "DNF",
            #[cfg(target_os = "linux")]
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
            #[cfg(target_os = "linux")]
            Self::Apt => {
                let mut cmd = Command::new("apt-cache");
                cmd.args(["search", "--names-only", "--", query]);
                cmd
            }
            #[cfg(target_os = "linux")]
            Self::Dnf => {
                let mut cmd = Command::new("dnf");
                cmd.args(["-q", "search", "--", query]);
                cmd
            }
            #[cfg(target_os = "linux")]
            Self::Pacman => {
                let mut cmd = Command::new("pacman");
                cmd.args(["-Ss", "--", query]);
                cmd
            }
        }
    }

    fn install(self, package: &str) -> Result<Command, String> {
        #[cfg(target_os = "linux")]
        let mut cmd = Command::new("pkexec");
        #[cfg(windows)]
        let mut cmd = winget();
        match self {
            #[cfg(windows)]
            Self::Winget => cmd.args(["install", "--source", "winget", "--exact", "--disable-interactivity", "--id", package]),
            #[cfg(target_os = "linux")]
            Self::Apt => {
                let output = Command::new("apt-cache").args(["pkgnames", "--", package])
                    .output().map_err(|err| format!("Could not look up the package: {err}"))?;
                if !output.status.success() || !String::from_utf8_lossy(&output.stdout).lines().any(|name| name == package) {
                    return Err(format!("No exact APT package named {package}."));
                }
                cmd.args(["apt-get", "install", "--no-remove", "-y", "--", package])
            }
            #[cfg(target_os = "linux")]
            Self::Dnf => cmd.args(["dnf", "install", "-y", "--", package]),
            #[cfg(target_os = "linux")]
            Self::Pacman => {
                let lookup = Command::new("pacman").args(["-Si", "--", package])
                    .stdout(Stdio::null()).stderr(Stdio::null()).status()
                    .map_err(|err| format!("Could not look up the package: {err}"))?;
                if !lookup.success() {
                    return Err(format!("No exact Pacman package named {package}."));
                }
                cmd.args(["pacman", "-S", "--needed", "--noconfirm", "--", package])
            }
        };
        Ok(cmd)
    }
}

#[cfg(windows)]
fn winget() -> Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new("winget.exe");
    cmd.creation_flags(0x08000000);
    
    cmd
}

fn valid_package(package: &str) -> bool {
    package.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && package.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".+_-".contains(&byte))
}

pub(super) fn render(state: &mut AppsManagerState, ctx: &egui::Context, palette: &crate::theme::ThemePalette) {
    let installer = &mut state.package_installer;
    if let Some(rx) = &installer.search {
        match rx.try_recv() {
            Ok(results) => {
                installer.results = results;
                installer.search = None;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                installer.results = "Package search stopped unexpectedly.".into();
                installer.search = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
    if !installer.open {
        return;
    }
    let mut open = true;
    egui::Window::new("Install packages")
        .id(egui::Id::new("apps_package_installer"))
        .open(&mut open)
        .default_width(560.0)
        .show(ctx, |ui| {
            let Some(manager) = Manager::detect() else {
                ui.label("No supported package manager found. This menu supports APT, DNF, and Pacman.");
                return;
            };
            ui.label(egui::RichText::new(manager.label()).color(palette.text_muted));
            ui.horizontal(|ui| {
                let search = ui.add(egui::TextEdit::singleline(&mut installer.query)
                    .hint_text("Search by package name"));
                let query = installer.query.trim();
                let enabled = !query.is_empty() && !query.starts_with('-') && installer.search.is_none();
                let submit = search.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                if ui.add_enabled(enabled, egui::Button::new("Search")).clicked() || (enabled && submit) {
                    let (tx, rx) = mpsc::channel();
                    installer.search = Some(rx);
                    installer.results.clear();
                    let query = query.to_owned();
                    let ctx = ctx.clone();
                    thread::spawn(move || {
                        let results = match manager.search(&query).stdin(Stdio::null()).output() {
                            Ok(output) => {
                                let stdout = String::from_utf8_lossy(&output.stdout);
                                let stderr = String::from_utf8_lossy(&output.stderr);
                                let text = if output.status.success() || stderr.trim().is_empty() {
                                    stdout.trim()
                                } else {
                                    stderr.trim()
                                };
                                if text.is_empty() {
                                    if output.status.success() { "No packages found.".into() }
                                    else { format!("Package search failed ({})", output.status) }
                                } else {
                                    text.lines().take(250).collect::<Vec<_>>().join("\n")
                                }
                            }
                            Err(error) => format!("Could not run {}: {error}", manager.label()),
                        };
                        let _ = tx.send(results);
                        ctx.request_repaint();
                    });
                }
                if installer.search.is_some() {
                    ui.spinner();
                }
            });
            if !installer.results.is_empty() {
                egui::ScrollArea::both().max_height(260.0).show(ui, |ui| {
                    ui.add(egui::TextEdit::multiline(&mut installer.results.as_str())
                        .font(egui::TextStyle::Monospace).code_editor().desired_width(ui.available_width()));
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut installer.package).hint_text(
                    if cfg!(windows) { "Exact package ID from results" } else { "Exact package name from results" },
                ));
                let package = installer.package.trim();
                let ready = valid_package(package) && !state.task_running && !state.loading && !state.checking_updates;
                if ui.add_enabled(ready, egui::Button::new("Download and install")).clicked() {
                    let package = package.to_owned();
                    let tx = state.tx.clone();
                    let ctx = ctx.clone();
                    state.task_running = true;
                    installer.open = false;
                    thread::spawn(move || {
                        let _ = tx.send(AppsEvent::TaskStarted { title: format!("Installing {package}") });
                        ctx.request_repaint();
                        let result = manager.install(&package).and_then(|mut cmd| {
                            stream_command_output(cmd.stdin(Stdio::null()), &tx, &ctx)
                        });
                        let success = matches!(result, Ok(true));
                        let summary = match result {
                            Ok(true) => format!("Installed {package}."),
                            Ok(false) => format!("Installation failed for {package}. See the task log."),
                            Err(error) => error,
                        };
                        let _ = tx.send(AppsEvent::TaskFinished { success, summary, refresh_needed: success });
                        ctx.request_repaint();
                    });
                }
            });
        });
    installer.open &= open;
}

#[cfg(test)]
mod tests {
    use super::valid_package;

    #[test]
    fn install_accepts_package_ids_but_rejects_options_and_paths() {
        assert!(valid_package("VideoLAN.VLC"));
        assert!(valid_package("libstdc++6"));
        for input in ["", "--help", "../file", "a b", "a*", "a=1"] {
            assert!(!valid_package(input));
        }
    }
}

