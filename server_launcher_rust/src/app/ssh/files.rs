use super::*;

mod backend;
mod model;
mod transfers;
mod ui;

use backend::{Event, Job, Outcome, Worker};
use model::{Entry, Kind, Listing};
use std::collections::BTreeSet;
use transfers::Transfer;

#[derive(Clone)]
enum Prompt {
    Create(bool),
    Rename(String),
    Delete(Vec<String>),
    Compress(Vec<String>),
    Extract(String),
    InstallMicro(String),
    RunShell(String),
}

#[derive(Clone, Default)]
struct RemoteFiles {
    listing: Option<Arc<Listing>>,
    scroll_to_top: bool,
    worker: Option<Worker>,
    transfer: bool,
    changing: bool,
    refreshing_after_change: bool,
    progress: Option<transfers::Progress>,
    notice: Option<(String, bool)>,
    history: Vec<String>,
    history_index: usize,
    history_target: Option<usize>,
    selected: BTreeSet<String>,
    anchor: Option<String>,
    clipboard: Option<(bool, Vec<String>)>,
    filter: String,
    hidden: bool,
    sort: usize,
    descending: bool,
    address: Option<(String, bool)>,
    prompt: Option<Prompt>,
    name: String,
    format: usize,
}

impl RemoteFiles {
    fn directory(&self) -> Option<&str> {
        self.listing.as_ref().map(|listing| listing.path.as_str())
    }

    fn start(&mut self, host: &SshRemoteHost, ctx: &egui::Context, job: Job) {
        if self.worker.is_none() {
            self.notice = None;
            self.progress = None;
            self.transfer = matches!(job, Job::Transfer(_));
            self.changing = !matches!(
                job,
                Job::List(_) | Job::Micro(_, _) | Job::RunPython(_) | Job::RunShell(_, _)
            );
            self.worker = Some(backend::start(host, job, ctx.clone()));
        }
    }

    fn poll(&mut self, host: &SshRemoteHost, ctx: &egui::Context) {
        let Some(worker) = &self.worker else { return };
        let result = {
            let receiver = worker.events.lock().unwrap();
            loop {
                match receiver.try_recv() {
                    Ok(Event::Progress(progress)) => self.progress = Some(progress),
                    Ok(Event::Finished(result)) => break result,
                    Err(std::sync::mpsc::TryRecvError::Empty) => return,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        break Err("File worker disconnected.".into())
                    }
                }
            }
        };
        self.worker = None;
        self.progress = None;
        self.transfer = false;
        let changing = std::mem::take(&mut self.changing);

        match result {
            Ok(Outcome::MicroMissing(path)) => self.prompt = Some(Prompt::InstallMicro(path)),
            Ok(Outcome::TerminalOpened(message)) => self.notice = Some((message.into(), false)),
            Ok(Outcome::Listing(listing)) => {
                if let Some(index) = self.history_target.take() {
                    self.history_index = index;
                } else if self.history.get(self.history_index) != Some(&listing.path) {
                    self.history.truncate(self.history_index + 1);
                    self.history.push(listing.path.clone());
                    self.history_index = self.history.len() - 1;
                }
                if self.directory() != Some(&listing.path) {
                    self.scroll_to_top = true;
                    self.selected.clear();
                    self.anchor = None;
                    self.filter.clear();
                } else {
                    let names: BTreeSet<_> = listing
                        .entries
                        .iter()
                        .map(|entry| entry.name.as_str())
                        .collect();
                    self.selected.retain(|name| names.contains(name.as_str()));
                }
                self.listing = Some(Arc::new(listing));
            }
            Ok(Outcome::Changed { message, moved }) => {
                if let Some(path) = self.directory().map(str::to_owned) {
                    self.start(host, ctx, Job::List(path));
                    self.refreshing_after_change = true;
                }
                self.notice = Some((message, false));
                if moved {
                    self.clipboard = None;
                }
            }
            Err(error) => {
                self.history_target = None;
                if self.refreshing_after_change {
                    let previous = self.notice.take().map(|(text, _)| text).unwrap_or_default();
                    self.notice = Some((format!("{previous}\nCould not refresh: {error}"), true));
                } else {
                    if changing {
                        if let Some(path) = self.directory().map(str::to_owned) {
                            self.start(host, ctx, Job::List(path));
                            self.refreshing_after_change = true;
                        }
                    }
                    self.notice = Some((error, true));
                }
            }
        }
        if self.worker.is_none() {
            self.refreshing_after_change = false;
        }
    }
}

impl LauncherApp {
    pub(super) fn render_remote_files(&self, ui: &mut Ui, host: &SshRemoteHost) {
        let id = egui::Id::new(("remote_files_explorer", &host.id));
        let mut files = ui
            .ctx()
            .data_mut(|data| data.remove_temp::<RemoteFiles>(id))
            .unwrap_or_default();
        files.poll(host, ui.ctx());
        if files.worker.is_none() && files.listing.is_none() && files.notice.is_none() {
            files.start(host, ui.ctx(), Job::List(".".into()));
        }
        ui::explorer(ui, id, host, &self.palette(), &mut files);
        ui.ctx().data_mut(|data| data.insert_temp(id, files));
    }
}

pub(crate) struct DesktopTransfer {
    worker: Worker,
    pub(crate) progress: String,
    pub(crate) fraction: Option<f32>,
    pub(crate) speed: Option<u64>,
    pub(crate) next: Option<String>,
}

impl DesktopTransfer {
    pub(crate) fn upload_to(
        host: &crate::config::SshRemoteHost,
        paths: Vec<std::path::PathBuf>,
        directory: String,
        ctx: Context,
    ) -> Self {
        Self {
            worker: backend::start(host, Job::DesktopUploadTo(paths, directory), ctx),
            progress: "Preparing upload…".into(),
            fraction: None,
            speed: None,
            next: None,
        }
    }

    pub(crate) fn clipboard_download(
        host: &crate::config::SshRemoteHost,
        paths: Vec<String>,
        directory: std::path::PathBuf,
        ctx: Context,
    ) -> Self {
        Self {
            worker: backend::start(host, Job::DesktopClipboardDownload(paths, directory), ctx),
            progress: "Preparing download…".into(),
            fraction: None,
            speed: None,
            next: None,
        }
    }

    pub(crate) fn poll(&mut self) -> Option<Result<String, String>> {
        use std::sync::mpsc::TryRecvError;
        let events = self.worker.events.lock().unwrap();
        loop {
            match events.try_recv() {
                Ok(Event::Progress(progress)) => {
                    self.progress = format!(
                        "{} {} · item {} of {} · {} / {}",
                        progress.direction,
                        progress.name,
                        progress.completed + 1,
                        progress.count,
                        crate::sensors::format_bytes(progress.bytes),
                        progress.total_bytes.map_or_else(
                            || "size unknown".into(),
                            crate::sensors::format_bytes,
                        ),
                    );
                    self.fraction = progress
                        .total_bytes
                        .filter(|total| *total > 0)
                        .map(|total| (progress.bytes as f32 / total as f32).clamp(0.0, 1.0));
                    self.speed = progress.speed;
                    self.next = progress.next;
                }
                Ok(Event::Finished(result)) => return Some(result.and_then(|outcome| match outcome {
                    Outcome::Changed { message, .. } => Ok(message),
                    _ => Err("Unexpected transfer result.".into()),
                })),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => return Some(Err("Transfer worker stopped.".into())),
            }
        }
    }

    pub(crate) fn cancel(&self) {
        self.worker.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Drop for DesktopTransfer {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[derive(Default)]
pub(crate) struct DesktopDirectoryPicker {
    files: RemoteFiles,
}

impl DesktopDirectoryPicker {
    pub(crate) fn show(
        &mut self,
        ctx: &Context,
        host: &SshRemoteHost,
        id: egui::Id,
    ) -> Option<Option<String>> {
        if self.files.listing.is_none()
            && self.files.worker.is_none()
            && self.files.notice.is_none()
        {
            self.files.start(host, ctx, Job::List(upload_directory(host).into()));
        }
        self.files.poll(host, ctx);

        let current = self.files.directory().map(str::to_owned);
        let mut folders = self
            .files
            .listing
            .iter()
            .flat_map(|listing| &listing.entries)
            .filter(|entry| entry.kind == Kind::Folder)
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>();
        folders.sort_by_cached_key(|name| name.to_lowercase());

        let loading = self.files.worker.is_some();
        let ready = current.is_some() && !loading && self.files.notice.is_none();
        let mut navigate = None;
        let mut confirm = false;
        let mut cancel = false;
        let width = (ctx.screen_rect().width() - 52.0).clamp(230.0, 480.0);
        let list_height = (ctx.screen_rect().height() - 245.0).clamp(95.0, 260.0);
        egui::Window::new("Choose SSH upload folder")
            .id(id)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .min_width(width)
            .max_width(width)
            .frame(egui::Frame::window(&ctx.style()).inner_margin(egui::Margin::same(16.0)))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                let colors = ui.visuals().clone();
                let button = |label: String| {
                    egui::Button::new(egui::RichText::new(label).size(12.0))
                        .rounding(egui::Rounding::same(7.0))
                        .min_size(egui::vec2(0.0, 28.0))
                };

                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(crate::lucide::UPLOAD).size(16.0).color(colors.hyperlink_color));
                    ui.label(egui::RichText::new("Upload files").size(17.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        cancel |= ui.add(button(crate::lucide::X.into()).frame(false)).on_hover_text("Close").clicked();
                    });
                });
                ui.label(egui::RichText::new(&host.name).size(12.0).color(colors.weak_text_color()));
                ui.add_space(4.0);

                ui.horizontal(|ui| {
                    let can_go_up = !loading && current.as_deref().is_some_and(|path| path != "/");
                    if ui.add_enabled(can_go_up, button(format!("{} Up", crate::lucide::ARROW_UP))).clicked() {
                        navigate = current.as_deref().and_then(remote_parent);
                    }
                    if ui.add_enabled(!loading, button(crate::lucide::REFRESH_CW.into())).on_hover_text("Refresh folders").clicked() {
                        navigate = Some(current.clone().unwrap_or_else(|| upload_directory(host).into()));
                    }
                    let path = current.as_deref().unwrap_or_else(|| upload_directory(host));
                    ui.add(egui::Label::new(egui::RichText::new(path).monospace().size(11.5)).truncate())
                        .on_hover_text(path);
                });

                egui::Frame::none()
                    .fill(colors.extreme_bg_color)
                    .rounding(egui::Rounding::same(8.0))
                    .inner_margin(egui::Margin::same(6.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_min_height(list_height);
                        if loading {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Reading SSH folders…");
                            });
                        } else if let Some((message, failed)) = &self.files.notice {
                            ui.label(egui::RichText::new(message).color(if *failed {
                                colors.error_fg_color
                            } else {
                                colors.text_color()
                            }));
                        } else if folders.is_empty() {
                            ui.label(egui::RichText::new("No subfolders. You can upload to this folder.").color(colors.weak_text_color()));
                        } else if let Some(path) = current.as_deref() {
                            egui::ScrollArea::vertical()
                                .id_salt(id.with("folders"))
                                .max_height(list_height)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    for name in &folders {
                                        let row = button(format!("{}   {name}", crate::lucide::FOLDER))
                                            .frame(false)
                                            .wrap_mode(egui::TextWrapMode::Truncate);
                                        let response = ui.allocate_ui_with_layout(
                                            egui::vec2(ui.available_width(), 28.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| ui.add(row.min_size(egui::vec2(0.0, 28.0))),
                                        ).inner;
                                        if response.on_hover_text(*name).clicked() {
                                            navigate = Some(model::join(path, name));
                                        }
                                    }
                                });
                        }
                    });

                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    confirm = ui.add_enabled(
                        ready,
                        egui::Button::new(egui::RichText::new(format!("{} Upload here", crate::lucide::UPLOAD))
                            .size(12.0).strong().color(colors.widgets.active.fg_stroke.color))
                            .rounding(egui::Rounding::same(7.0))
                            .min_size(egui::vec2(0.0, 30.0))
                            .fill(colors.selection.bg_fill),
                    ).clicked();
                    cancel |= ui.add(button("Cancel".into())).clicked()
                        || ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                });
            });

        if cancel {
            return Some(None);
        }
        if let Some(path) = navigate {
            self.files.start(host, ctx, Job::List(path));
        }
        if confirm {
            return current.map(Some);
        }
        None
    }
}

fn remote_parent(path: &str) -> Option<String> {
    (path != "/").then(|| {
        path.rsplit_once('/')
            .map(|(parent, _)| if parent.is_empty() { "/" } else { parent })
            .unwrap_or("/")
            .to_owned()
    })
}

fn upload_directory(host: &SshRemoteHost) -> &str {
    let directory = host.remote_cwd.trim();
    if directory.is_empty() { "." } else { directory }
}

#[cfg(test)]
mod directory_picker_tests {
    use super::remote_parent;

    #[test]
    fn remote_parent_stops_at_root_and_handles_home_paths() {
        assert_eq!(remote_parent("/"), None);
        assert_eq!(remote_parent("/home"), Some("/".into()));
        assert_eq!(remote_parent("/home/user"), Some("/home".into()));
    }
}
