//! Deliberate Linux first use, separate from both the live legacy session
//! and the normal password gate. No password crosses a process boundary.
use super::{
    cold_close::NewPassword,
    storage_backup::{inspect_first_protection, review_first_protection, BackupPreview, MigrationTrust},
    AppSettingsStorage, ConfigFile, LauncherApp,
};
use eframe::egui::{self, Context, Ui, ViewportCommand};
use launcher_core::vault::profile::{ConfigRoot, ConfigRootResolution, ReviewedMigration};
use std::{
    cell::Cell,
    ffi::OsString,
    fs::{self, File, Permissions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{fs::MetadataExt, fs::PermissionsExt, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

pub(crate) const MODE: &str = "--internal-review-first-protection";
const UNAVAILABLE: &str = "Could not safely reopen this profile for setup. Close other launchers and start again in Settings → Security.";
const STAMP_SIZE: usize = 32;
const REVIEW_TIMEOUT: Duration = Duration::from_secs(300);
type Stamp = [u8; STAMP_SIZE];

#[cfg(any(test, all(feature = "protected-startup-lab", debug_assertions)))]
pub(super) mod fixtures;

/// A receipt is released only after the normal desktop loop certified its
/// shutdown. A killed parent cannot hand one off, and no file remembers it.
#[derive(Clone, Default)]
pub(crate) struct Handoff(Rc<Cell<Option<Stamp>>>);

impl Handoff {
    pub(crate) fn restart_if_ready(&self) -> eframe::Result<()> {
        let Some(stamp) = self.0.take() else {
            return Ok(());
        };
        let ticket = ticket_file(&stamp).map_err(window_error)?;
        let mut launch = Command::new("/proc/self/exe");
        let fd = transfer_ticket(&mut launch, ticket).map_err(window_error)?;
        launch.arg(MODE).arg(fd.to_string());
        Err(window_error(launch.exec()))
    }
}

fn transfer_ticket(launch: &mut Command, ticket: File) -> io::Result<i32> {
    let fd = ticket.as_raw_fd();
    if fd < 3 {
        return Err(invalid_ticket());
    }
    // No credential or setup approval is transferred. The child owns and
    // closes the descriptor before its review. The closure owns the file
    // so a failure cannot reopen an unrelated descriptor.
    // SAFETY: fcntl with fixed arguments is an async-signal-safe syscall.
    unsafe {
        launch.pre_exec(move || {
            if libc::fcntl(ticket.as_raw_fd(), libc::F_SETFD, 0) == -1 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    Ok(fd)
}

fn ticket_file(stamp: &Stamp) -> io::Result<File> {
    let mut ticket = tempfile::tempfile()?;
    ticket.set_permissions(Permissions::from_mode(0o600))?;
    ticket.write_all(stamp)?;
    ticket.seek(SeekFrom::Start(0))?;
    Ok(ticket)
}

fn invalid_ticket() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, UNAVAILABLE)
}

fn read_ticket(mut args: impl Iterator<Item = OsString>) -> io::Result<Stamp> {
    let fd = args
        .next()
        .and_then(|s| s.to_str().and_then(|s| s.parse::<i32>().ok()))
        .filter(|&fd| fd >= 3)
        .ok_or_else(invalid_ticket)?;
    if args.next().is_some() {
        return Err(invalid_ticket());
    }
    // SAFETY: check the newly inherited file descriptor before taking sole
    // ownership. Reject library-owned descriptors (they are close-on-exec).
    unsafe {
        if libc::fcntl(fd, libc::F_GETFD) != 0
            || libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) != 0
        {
            return Err(invalid_ticket());
        }
    }
    // SAFETY: validated live inherited descriptor; consumed once at startup.
    read_stamp(unsafe { File::from_raw_fd(fd) })
}

fn read_stamp(mut ticket: File) -> io::Result<Stamp> {
    let metadata = ticket.metadata()?;
    // SAFETY: geteuid has no arguments and doesn't retain memory.
    if !metadata.is_file()
        || metadata.nlink() != 0
        || metadata.mode() & 0o7777 != 0o600
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.len() != STAMP_SIZE as u64
        || ticket.stream_position()? != 0
    {
        return Err(invalid_ticket());
    }
    let mut stamp = [0; STAMP_SIZE];
    ticket.read_exact(&mut stamp)?;
    Ok(stamp)
}

fn root_and_environment() -> Result<(ConfigRoot, LocalDependencies), String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .ok_or(UNAVAILABLE)?;
    let selected = ConfigRoot::resolve(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        Some(home.as_os_str()),
    )
    .map_err(|_| UNAVAILABLE)?;
    let ConfigRootResolution::Resolved(root) = selected else {
        return Err(UNAVAILABLE.into());
    };
    let dependencies = LocalDependencies::new(&home);
    dependencies.check()?;
    Ok((root, dependencies))
}

#[derive(Clone)]
struct LocalDependencies {
    autostart: PathBuf,
}

impl LocalDependencies {
    fn new(home: &Path) -> Self {
        Self {
            autostart: home.join(".config/autostart/server_launcher.desktop"),
        }
    }

    fn check(&self) -> Result<(), String> {
        fn absent(path: &Path) -> bool {
            matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
        }
        if !absent(&self.autostart) {
            return Err("Turn off Start at login and check that the startup entry is accessible before reviewing protection.".into());
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Controls {
    handoff: Option<Handoff>,
    pending: Option<Stamp>,
    error: Option<String>,
}

impl Controls {
    pub(super) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn certify_exit(&mut self) {
        if let (Some(ready), Some(stamp)) = (&self.handoff, self.pending.take()) {
            ready.0.set(Some(stamp));
        }
    }
}

impl LauncherApp {
    pub(crate) fn enable_first_protection(&mut self, handoff: Handoff, can_restart: bool) {
        if can_restart && self.settings_storage.is_legacy() {
            self.cold_close.first_use.handoff = Some(handoff);
        }
    }

    pub(super) fn first_protection_controls(&mut self, ui: &mut Ui) {
        if self.cold_close.first_use.handoff.is_none() {
            return;
        }
        ui.add_space(8.0);
        ui.label("Checks your saved settings and login bindings, then opens a separate review to set your startup password.");
        if ui.button("Migrate legacy JSON to vault").clicked() {
            self.cold_close.first_use.error = self.restart_for_first_protection(ui.ctx()).err();
        }
        if let Some(reason) = &self.cold_close.first_use.error {
            ui.label(reason);
        }
        if self.config_path.parent().is_some_and(|directory| {
            fs::symlink_metadata(directory).is_ok_and(|metadata| {
                metadata.is_dir() && metadata.mode() & 0o7777 != 0o700
            })
        }) && ui.button("Make profile folder private").clicked() {
            let confirmed = rfd::MessageDialog::new()
                .set_title("Make the profile folder private?")
                .set_description("Give only your Linux account access to the Server Launcher profile folder. This changes the folder permissions to 0700 and keeps the settings files as they are.")
                .set_buttons(rfd::MessageButtons::YesNo)
                .show() == rfd::MessageDialogResult::Yes;
            if confirmed {
                match self.make_legacy_directory_private() {
                    Ok(()) => self.cold_close.first_use.error = None,
                    Err(reason) => self.cold_close.first_use.error = Some(reason),
                }
            }
        }
    }

    fn make_legacy_directory_private(&self) -> Result<(), String> {
        if !self.settings_storage.is_legacy() || self.config_path != ConfigFile::default_path() {
            return Err(UNAVAILABLE.into());
        }
        let ConfigRootResolution::Resolved(root) = ConfigRoot::resolve(
            std::env::var_os("XDG_CONFIG_HOME").as_deref(),
            std::env::var_os("HOME").as_deref(),
        ).map_err(|_| UNAVAILABLE)? else {
            return Err(UNAVAILABLE.into());
        };
        root.make_legacy_directory_private().map_err(|_| {
            "Could not make the profile folder private. Verify that you own the folder and that servers.json is a private, regular file.".into()
        })
    }

    fn check_first_protection(&self) -> Result<Stamp, String> {
        if self.config_load_error.is_some() {
            return Err("Resolve the settings load error before checking protection eligibility.".into());
        }
        if !matches!(self.settings_storage, AppSettingsStorage::Legacy(_))
            || self.config_path != ConfigFile::default_path()
        {
            return Err(UNAVAILABLE.into());
        }
        let (root, _) = root_and_environment()?;
        inspect_first_protection(&root, &self.build_config_snapshot(self.ssh_hosts.clone()))
    }

    fn restart_for_first_protection(&mut self, ctx: &Context) -> Result<(), String> {
        let stamp = self.check_first_protection()?;
        self.idle_desktop(ctx)?;
        self.seal_desktop(ctx)?;
        self.cold_close.first_use.pending = Some(stamp);
        Ok(())
    }
}

fn window_error(error: impl std::fmt::Display) -> eframe::Error {
    eframe::Error::AppCreation(Box::new(io::Error::other(error.to_string())))
}

/// True only after a successful commit and a deliberate request to proceed
/// to normal unlock. Refusal or cancellation cannot fall into legacy startup.
pub(crate) fn run(
    args: impl Iterator<Item = OsString>,
    dumps_disabled: bool,
) -> eframe::Result<bool> {
    if !dumps_disabled
        || std::env::var_os("SERVER_LAUNCHER_ASKPASS_HOST").is_some()
        || std::env::var_os(crate::remote_desktop::session::protected_direct::AUTH_FD).is_some()
        || std::env::var_os("SERVER_LAUNCHER_ADB_THEME").is_some()
    {
        return Err(window_error(UNAVAILABLE));
    }
    let stamp = read_ticket(args).map_err(window_error)?;
    let review = open_review(&stamp);
    let output = Rc::new(Cell::new(false));
    let accepted = output.clone();
    let scratch = tempfile::tempdir().map_err(window_error)?;
    let options = eframe::NativeOptions {
        event_loop_builder: crate::launcher_event_loop_builder(),
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([530.0, 365.0])
            .with_min_inner_size([340.0, 260.0]),
        persist_window: false,
        persistence_path: Some(scratch.path().join("first-protection.ron")),
        ..Default::default()
    };
    eframe::run_native(
        "Review settings protection",
        options,
        Box::new(move |cc| {
            style_vault_window(&cc.egui_ctx);
            let retry_stamp = review.is_err().then_some(stamp);
            let phase = match review {
                Ok(review) => Phase::Review(Box::new(review)),
                Err(reason) => Phase::Refused(reason),
            };
            Ok(Box::new(SetupWindow { phase, accepted, retry_stamp }))
        }),
    )?;
    Ok(output.get())
}

fn open_review(stamp: &Stamp) -> Result<Review, String> {
    let (root, dependencies) = root_and_environment()?;
    let (review, preview, trust) = review_first_protection(root, stamp)?;
    Ok(Review::new(review, preview, trust, dependencies))
}

pub(super) fn style_vault_window(ctx: &egui::Context) {
    // Appearance settings are encrypted until unlock, so use the default theme.
    let palette = crate::theme::ThemeMode::Dark.palette();
    palette.apply_to_context(ctx);
    let mut style = (*ctx.style()).clone();
    style.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(22.0));
    style.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(14.0));
    style.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 8.0);
    ctx.set_style(style);
}

struct Review {
    review: ReviewedMigration,
    preview: BackupPreview,
    trust: MigrationTrust,
    password: Option<NewPassword>,
    expires: Instant,
    dependencies: LocalDependencies,
}

impl Review {
    fn new(
        review: ReviewedMigration,
        preview: BackupPreview,
        trust: MigrationTrust,
        dependencies: LocalDependencies,
    ) -> Self {
        Self {
            review,
            preview,
            trust,
            dependencies,
            password: None,
            expires: Instant::now() + REVIEW_TIMEOUT,
        }
    }
}

enum Phase {
    Review(Box<Review>),
    Saving(thread::JoinHandle<Result<(), String>>),
    Completed,
    Refused(String),
}

struct SetupWindow {
    phase: Phase,
    accepted: Rc<Cell<bool>>,
    // Only initial review failures may retry. A failed activation can
    // leave staged evidence that needs a normal authenticated reopen.
    retry_stamp: Option<Stamp>,
}

impl SetupWindow {
    fn save(&mut self) {
        let Phase::Review(form) =
            std::mem::replace(&mut self.phase, Phase::Refused(UNAVAILABLE.into()))
        else {
            return;
        };
        let Review {
            review,
            password: Some(password),
            dependencies,
            trust,
            ..
        } = *form
        else {
            return;
        };
        self.phase = match thread::Builder::new()
            .name("First protection".into())
            .spawn(move || {
                dependencies.check()?;
                trust.verify()?;
                review.confirm(password.value().ok_or(UNAVAILABLE)?)
            }) {
            Ok(thread) => Phase::Saving(thread),
            Err(_) => Phase::Refused("Could not start protection. Nothing was changed.".into()),
        };
    }

    fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let close = |ctx: &Context| ctx.send_viewport_cmd(ViewportCommand::Close);
        ui.heading("Protect Server Launcher settings");
        match &mut self.phase {
            Phase::Review(form) => {
                if ui.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape))
                {
                    close(&ctx);
                    return;
                }
                let paused = ui
                    .input(|i| !i.focused || i.events.contains(&egui::Event::WindowFocused(false)));
                if paused {
                    form.password = None;
                    if ui.input(|i| i.focused) {
                        ctx.request_repaint();
                    }
                }
                let counts = &form.preview;
                ui.label(format!(
                    "{} servers · {} SSH hosts · {} scripts · {} saved commands · {} package downloads",
                    counts.servers, counts.ssh_hosts, counts.scripts, counts.saved_commands, counts.downloads
                ));
                if form.trust.count() != 0 {
                    ui.label(format!("{} verified RDP trust records will be kept in the vault.", form.trust.count()));
                }
                ui.label("This encrypts the active settings and creates a separate encrypted copy of the original. Your existing servers.json stays on disk unchanged and readable. Logs and other files are not encrypted.");
                ui.label("Verified remote passwords are copied into the encrypted vault. Existing system credential entries remain available for the migration archive.");
                ui.label("Both encrypted files start with this password. Changing the vault password later does not change the original archive password.");
                if paused {
                    ui.label("Focus this window to continue.");
                } else if let Some(password) = &mut form.password {
                    password.show(ui);
                    ui.label("Keep this password somewhere safe. You will need it to unlock settings after this step.");
                    let ready = password.value().is_some();
                    let confirm = ui
                        .horizontal(|ui| {
                            if ui.button("Cancel").clicked() {
                                close(ui.ctx());
                                false
                            } else {
                                ui.add_enabled(ready, egui::Button::new("Confirm encryption"))
                                    .clicked()
                            }
                        })
                        .inner;
                    if confirm {
                        self.save();
                    }
                } else {
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            close(ui.ctx());
                        } else if ui.button("Continue to password").clicked() {
                            form.password = Some(NewPassword::default());
                        }
                    });
                }
            }
            Phase::Saving(worker) => {
                if worker.is_finished() {
                    let Phase::Saving(worker) =
                        std::mem::replace(&mut self.phase, Phase::Completed)
                    else {
                        unreachable!()
                    };
                    match worker.join() {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => self.phase = Phase::Refused(error),
                        Err(_) => self.phase = Phase::Refused(UNAVAILABLE.into()),
                    }
                    ctx.request_repaint();
                } else {
                    if ctx.input(|i| i.viewport().close_requested()) {
                        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                    }
                    ui.label("Verifying the encrypted settings and original archive…");
                    ui.spinner();
                    ctx.request_repaint_after(Duration::from_millis(75));
                }
            }
            Phase::Completed => {
                ui.label("Your active settings are encrypted. Your original file was not changed.");
                ui.label("Enter your new password on the normal unlock screen. Setup did not sign you in.");
                if ui.button("Continue to unlock").clicked() {
                    self.accepted.set(true);
                    close(&ctx);
                }
            }
            Phase::Refused(reason) => {
                ui.label(reason.as_str());
                ui.label(
                    "The original settings were retained. Check the profile before reopening.",
                );
                ui.horizontal(|ui| {
                    if let Some(stamp) = self.retry_stamp {
                        if ui.button("Retry review").clicked() {
                            self.phase = match open_review(&stamp) {
                                Ok(review) => {
                                    self.retry_stamp = None;
                                    Phase::Review(Box::new(review))
                                }
                                Err(reason) => Phase::Refused(reason),
                            };
                        }
                    }
                    if ui.button("Close").clicked() {
                        close(&ctx);
                    }
                });
            }
        }
    }
}

impl eframe::App for SetupWindow {
    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().frame(egui::Frame::none()
            .fill(crate::theme::ThemeMode::Dark.palette().bg_app)
            .inner_margin(egui::Margin::same(20.0))).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.show(ui));
        });
    }
}
