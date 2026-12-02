use super::{actions::stream_command_output, model::AppsEvent, AppsManagerState};
use eframe::egui;
use std::{process::{Command, Stdio}, sync::mpsc, thread};

#[derive(Default)]
pub(super) struct PackageInstaller {
    pub(super) open: bool,
    query: String,
    selected: Option<usize>,
    results: Vec<Package>,
    message: String,
    search: Option<mpsc::Receiver<Result<Vec<Package>, String>>>,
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
        #[cfg(target_os = "linux")]
        Manager::Apt => {
            let (id, summary) = line.split_once(" - ")?;
            (id, id, "", summary)
        }
        #[cfg(target_os = "linux")]
        Manager::Dnf => {
            let (qualified, summary) = line.split_once(':').or_else(|| line.split_once(char::is_whitespace))?;
            let (id, _) = qualified.trim().rsplit_once('.')?;
            (id, id, "", summary.trim())
        }
        #[cfg(target_os = "linux")]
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

fn search_packages(manager: Manager, query: &str) -> Result<Vec<Package>, String> {
    let output = manager.search(query).stdin(Stdio::null()).output()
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
    let mut lines = stdout.lines();
    let mut columns = Vec::new();
    if cfg!(windows) {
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

fn result_columns(
    ui: &mut egui::Ui,
    cells: [&str; 4],
    icon: Option<&egui::TextureHandle>,
    row: bool,
    palette: &crate::theme::ThemePalette,
) {
    let width = (ui.available_width() - ui.spacing().item_spacing.x * 3.0).max(0.0);
    for (index, (text, fraction)) in cells.into_iter().zip([0.31, 0.34, 0.13, 0.22]).enumerate() {
        ui.allocate_ui_with_layout(
            egui::vec2(width * fraction, 22.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_max_width(width * fraction);
                if index == 0 {
                    if let Some(icon) = icon {
                        ui.image((icon.id(), egui::vec2(16.0, 16.0)));
                    } else {
                        ui.label(egui::RichText::new(crate::lucide::PACKAGE).color(palette.accent));
                    }
                }
                let label = egui::RichText::new(text).color(if row && index == 0 {
                    palette.text_primary
                } else {
                    palette.text_secondary
                });
                ui.add(egui::Label::new(label).truncate()).on_hover_text(text);
            },
        );
    }
}

pub(super) fn render(state: &mut AppsManagerState, ctx: &egui::Context, palette: &crate::theme::ThemePalette) {
    let installer = &mut state.package_installer;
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
    let mut open = true;
    egui::Window::new(format!("{}  Install packages", crate::lucide::PACKAGE))
        .id(egui::Id::new("apps_package_installer"))
        .open(&mut open)
        .default_width(680.0_f32.min(ctx.screen_rect().width() - 32.0).max(260.0))
        .collapsible(false)
        .show(ctx, |ui| {
            let Some(manager) = Manager::detect() else {
                ui.label("No supported package manager found. This menu supports APT, DNF, and Pacman.");
                return;
            };
            ui.label(egui::RichText::new(manager.label()).color(palette.text_muted));
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 130.0).max(90.0);
                let search = ui.add(egui::TextEdit::singleline(&mut installer.query)
                    .desired_width(width).hint_text("Search by package name"));
                let query = installer.query.trim();
                let enabled = !query.is_empty() && !query.starts_with('-') && installer.search.is_none();
                let submit = search.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                let button = egui::Button::new(format!("{}  Search", crate::lucide::SEARCH))
                    .fill(palette.accent_subtle);
                if ui.add_enabled(enabled, button).clicked() || (enabled && submit) {
                    let (tx, rx) = mpsc::channel();
                    installer.search = Some(rx);
                    installer.results.clear();
                    installer.selected = None;
                    installer.message.clear();
                    let query = query.to_owned();
                    let ctx = ctx.clone();
                    thread::spawn(move || {
                        let _ = tx.send(search_packages(manager, &query));
                        ctx.request_repaint();
                    });
                }
            });
            ui.add_space(6.0);
            egui::Frame::none().fill(palette.bg_input).rounding(8.0)
                .inner_margin(8.0).show(ui, |ui| {
                    ui.horizontal(|ui| result_columns(
                        ui,
                        ["Name", "Package ID", "Version", if cfg!(windows) { "Match" } else { "Details" }],
                        None, false, palette,
                    ));
                    ui.separator();
                    egui::ScrollArea::vertical().id_salt("package_results").max_height(270.0).show(ui, |ui| {
                        if installer.search.is_some() {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Searching packages…");
                            });
                        } else if installer.results.is_empty() {
                            let text = if installer.message.is_empty() { "Search to find packages." } else { &installer.message };
                            ui.label(egui::RichText::new(text).color(palette.text_muted));
                        }
                        for (index, package) in installer.results.iter().enumerate() {
                            let icon = state.apps.iter().enumerate()
                                .find(|(app_index, app)| app.id.eq_ignore_ascii_case(&package.id) && state.icons.contains_key(app_index))
                                .and_then(|(app_index, _)| state.icons.get(&app_index));
                            let row = egui::Frame::none().rounding(6.0)
                                .fill(if installer.selected == Some(index) { palette.accent_subtle } else { palette.bg_card })
                                .inner_margin(egui::Margin::symmetric(5.0, 4.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| result_columns(
                                        ui, [&package.name, &package.id, &package.version, &package.detail],
                                        icon, true, palette,
                                    ));
                                });
                            let response = ui.interact(row.response.rect, ui.id().with(("package", &package.id)), egui::Sense::click())
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            if response.clicked() {
                                installer.selected = Some(index);
                            }
                        }
                    });
                });
            ui.add_space(6.0);
            let selected = installer.selected.and_then(|index| installer.results.get(index));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ready = selected.is_some() && !state.task_running && !state.loading && !state.checking_updates;
                let button = egui::Button::new(egui::RichText::new(format!(
                    "{}  Download and install", crate::lucide::DOWNLOAD
                )).color(palette.accent_text)).fill(palette.accent).rounding(8.0);
                if ui.add_enabled(ready, button).clicked() {
                    let package = selected.unwrap().id.clone();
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
                let caption = selected.map_or("Select a package to install", |package| package.id.as_str());
                ui.add(egui::Label::new(egui::RichText::new(caption).color(palette.text_secondary)).truncate());
            });
        });
    installer.open &= open;
}
#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(package_row(Manager::Dnf, "curl.x86_64 : transfer data", &[]).unwrap().id, "curl");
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

