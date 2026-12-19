//! Linux desktop gate. A protected profile never enters the legacy
//! constructor or starts logging, scanning, services or scripts before login.
use super::{
    cold_close::NewPassword,
    protected_restore::ColdRestorePanel,
    storage_backup::cold_startup::{ColdStartup, ColdStartupBlock, ProtectedStartup},
    vault_input::SecretField,
    ConfigFile, StartupSettings,
};
use launcher_core::vault::{
    profile::{ConfigRoot, ConfigRootResolution, LegacyAccess},
    ConvenienceMode, KeyChangeError,
};
use std::{
    cell::RefCell,
    io,
    rc::Rc,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

pub(crate) struct Admission {
    pub(crate) settings: StartupSettings,
    // Unlike the replaceable JSON file, this descriptor stays locked for
    // the whole desktop lifetime, including unsaved edits.
    pub(crate) lease: Option<LegacyAccess>,
}

fn selected_root(
    xdg: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> Option<Arc<ConfigRoot>> {
    let ConfigRootResolution::Resolved(root) = ConfigRoot::resolve(xdg, home).ok()? else {
        return None;
    };
    matches!(
        ColdStartup::admit(&root, None),
        ColdStartup::Blocked(ColdStartupBlock::UnlockRequired)
    )
    .then(|| Arc::new(root))
}

pub(crate) fn desktop(
    probe: io::Result<Option<LegacyAccess>>,
    dumps_disabled: bool,
) -> eframe::Result<Option<Admission>> {
    if let Ok(lease) = probe {
        let settings = StartupSettings::open_legacy();
        // There was no parent at first use: never transfer a stale missing
        // state to the app if the directory appeared protected in between.
        let lease = if lease.is_some() {
            lease
        } else {
            LegacyAccess::reserve(&settings.path).map_err(error)?
        };
        return Ok(Some(Admission { settings, lease }));
    }
    let root = dumps_disabled
        .then(|| {
            selected_root(
                std::env::var_os("XDG_CONFIG_HOME").as_deref(),
                std::env::var_os("HOME").as_deref(),
            )
        })
        .flatten();
    if let Some(authority) = root.as_ref() {
        if ColdStartup::convenience_mode(authority) == ConvenienceMode::Automatic {
            if let ColdStartup::Active(active) = ColdStartup::admit_convenience(authority, None) {
                authority.recheck().map_err(error)?;
                let settings = StartupSettings::from_protected(ConfigFile::default_path(), active).map_err(error)?;
                return Ok(Some(Admission { settings, lease: None }));
            }
        }
    }
    let accepted = Rc::new(RefCell::new(None));
    let output = accepted.clone();
    // Do not load persisted desktop state into the lock window or keep
    // form/widget state on disk. The private directory is temporary.
    let scratch = tempfile::tempdir().map_err(error)?;
    let options = eframe::NativeOptions {
        event_loop_builder: crate::launcher_event_loop_builder(),
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([460.0, 360.0])
            .with_min_inner_size([360.0, 280.0]),
        persist_window: false,
        persistence_path: Some(scratch.path().join("gate.ron")),
        ..Default::default()
    };
    let authority = root.clone();
    eframe::run_native(
        "Unlock Server Launcher",
        options,
        Box::new(move |cc| {
            super::first_protection::style_vault_window(&cc.egui_ctx);
            Ok(Box::new(LockWindow::new(authority, output)))
        }),
    )?;
    let Some(active) = accepted.take() else {
        return Ok(None);
    };
    root.ok_or_else(|| error("Protected profile unavailable."))?
        .recheck()
        .map_err(error)?;
    let settings =
        StartupSettings::from_protected(ConfigFile::default_path(), active).map_err(error)?;
    Ok(Some(Admission {
        settings,
        lease: None,
    }))
}

fn error(e: impl std::fmt::Display) -> eframe::Error {
    eframe::Error::AppCreation(Box::new(io::Error::other(e.to_string())))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Unlock,
    Restore,
    Reset,
}

enum Outcome {
    Unlock(Box<ProtectedStartup>),
    Restore(Box<ProtectedStartup>),
    Reset,
    Rejected,
    Blocked,
}

struct LockWindow {
    root: Option<Arc<ConfigRoot>>,
    output: Rc<RefCell<Option<Box<ProtectedStartup>>>>,
    factor: SecretField,
    waiting: Option<thread::JoinHandle<Outcome>>,
    recovery: Option<NewPassword>,
    restore: Option<ColdRestorePanel>,
    failures: u32,
    retry_at: Instant,
    reset_done: bool,
    pin_enabled: bool,
    pin_login: bool,
}

impl LockWindow {
    fn new(
        root: Option<Arc<ConfigRoot>>,
        output: Rc<RefCell<Option<Box<ProtectedStartup>>>>,
    ) -> Self {
        let pin_enabled = root.as_ref().is_some_and(|root| {
            ColdStartup::convenience_mode(root) == ConvenienceMode::Pin
        });
        Self {
            root,
            output,
            factor: Default::default(),
            waiting: None,
            recovery: None,
            restore: None,
            failures: 0,
            retry_at: Instant::now(),
            reset_done: false,
            pin_enabled,
            pin_login: pin_enabled,
        }
    }

    fn submit(&mut self, action: Action) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if self.waiting.is_some()
            || self.restore.is_some()
            || self.output.borrow().is_some()
            || Instant::now() < self.retry_at
            || self.factor.secret().is_empty()
            || (action == Action::Reset) != self.recovery.is_some()
            || (self.recovery.is_none() && self.pin_login
                && (action != Action::Unlock || !self.factor.valid_pin()))
            || self
                .recovery
                .as_ref()
                .is_some_and(|new| new.value().is_none() || self.factor.secret().len() != 43)
        {
            return;
        }
        let factor = std::mem::take(&mut self.factor);
        let replacement = self.recovery.as_mut().map(std::mem::take);
        let pin_login = self.pin_login;
        self.reset_done = false;
        // The reset worker can return a receipt, never a signed-in session.
        let worker = thread::Builder::new()
            .name("Vault login".into())
            .spawn(move || {
                if let Some(new) = replacement {
                    let Some(password) = new.value() else {
                        return Outcome::Rejected;
                    };
                    return match ColdStartup::reset_password_with_recovery(
                        &root,
                        factor.secret(),
                        password,
                    ) {
                        Ok(()) => Outcome::Reset,
                        Err(KeyChangeError::Rejected) => Outcome::Rejected,
                        Err(KeyChangeError::ReopenRequired) => Outcome::Blocked,
                    };
                }
                let admission = if pin_login && action == Action::Unlock {
                    ColdStartup::admit_convenience(&root, Some(factor.secret()))
                } else {
                    ColdStartup::admit(&root, Some(factor.secret()))
                };
                match admission {
                    ColdStartup::Active(active) => match action {
                        Action::Unlock => Outcome::Unlock(active),
                        Action::Restore => Outcome::Restore(active),
                        Action::Reset => Outcome::Blocked,
                    },
                    ColdStartup::Blocked(ColdStartupBlock::Authentication) => Outcome::Rejected,
                    _ => Outcome::Blocked,
                }
            });
        match worker {
            Ok(worker) => self.waiting = Some(worker),
            Err(_) => self.root = None,
        }
    }

    fn poll(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(worker) = self.waiting.take() else {
            return false;
        };
        let ctx = ui.ctx();
        if !worker.is_finished() {
            self.waiting = Some(worker);
            ui.label(if self.recovery.is_some() {
                "Resetting password…"
            } else {
                "Unlocking…"
            });
            ui.spinner();
            return true;
        }
        match worker.join().unwrap_or(Outcome::Blocked) {
            Outcome::Unlock(active) => {
                self.output.replace(Some(active));
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Outcome::Restore(active) => {
                // Transfer the sole session to cold review, never LauncherApp.
                self.restore = Some(ColdRestorePanel::select(active));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(570.0, 490.0)));
            }
            Outcome::Reset => {
                self.recovery = None;
                self.reset_done = true;
                self.pin_login = false;
                self.pin_enabled = self.root.as_ref().is_some_and(|root| ColdStartup::convenience_mode(root) == ConvenienceMode::Pin);
                self.failures = 0;
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(460.0, 360.0)));
            }
            Outcome::Rejected => {
                self.failures = (self.failures + 1).min(6);
                self.retry_at = Instant::now() + Duration::from_secs(1 << (self.failures - 1));
            }
            Outcome::Blocked => self.root = None,
        }
        ctx.request_repaint();
        true
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        if let Some(panel) = &mut self.restore {
            panel.show(ui);
            return;
        }
        let palette = crate::theme::ThemeMode::Dark.palette();
        ui.horizontal(|ui| {
            super::render_app_logo(ui, 40.0, palette.bg_app);
            ui.vertical(|ui| {
                ui.heading("Server Launcher");
                ui.label(egui::RichText::new("Password protection").color(palette.text_muted));
            });
        });
        ui.add_space(12.0);
        // A focus-loss event can share its batch with paste and restored focus.
        // Drop the entire input batch; never let it repopulate cleared fields.
        let blurred =
            ui.input(|i| !i.focused || i.events.contains(&egui::Event::WindowFocused(false)));
        if blurred {
            self.factor.clear();
            if self.waiting.is_none() {
                self.recovery = None;
            }
            if ui.input(|i| i.focused) {
                ui.ctx().request_repaint();
            }
        }
        if self.poll(ui) {
            return;
        }
        if self.root.is_none() {
            ui.label("The protected profile is busy, incomplete or unavailable. Close other launchers and check the profile before reopening. No legacy settings were loaded.");
            if ui.button("Close").clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        if blurred {
            ui.label("Focus this window to unlock your encrypted settings.");
            return;
        }
        let wait = self.retry_at.saturating_duration_since(Instant::now());
        if self.failures > 0 {
            ui.colored_label(palette.danger, "Could not verify the credentials.");
        }
        if !wait.is_zero() {
            ui.label(format!("Try again in {} seconds.", wait.as_secs() + 1));
            ui.ctx()
                .request_repaint_after(wait.min(Duration::from_secs(1)));
        }
        if let Some(new) = &mut self.recovery {
            ui.label("Reset this vault’s password with its saved recovery key. Older backups keep their original credentials.");
            self.factor
                .show(ui, "recovery", "43-character recovery key");
            new.show(ui);
            let ready = wait.is_zero() && self.factor.secret().len() == 43 && new.value().is_some();
            ui.horizontal_wrapped(|ui| {
                if ui.button("Back to unlock").clicked() {
                    self.factor.clear();
                    self.recovery = None;
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(460.0, 360.0)));
                } else if ui
                    .add_enabled(ready, egui::Button::new("Reset password"))
                    .clicked()
                {
                    self.submit(Action::Reset);
                }
            });
            return;
        }
        if self.reset_done {
            ui.label("Password reset. Sign in with the new password.");
        } else {
            ui.label("Unlock your encrypted settings to continue.");
        }
        egui::Frame::none().fill(palette.bg_card)
            .rounding(egui::Rounding::same(14.0))
            .inner_margin(egui::Margin::same(16.0))
            .show(ui, |ui| {
            ui.label(egui::RichText::new(if self.pin_login { "4-digit PIN" } else { "Master password" }).color(palette.text_secondary));
            let field = if self.pin_login {
                self.factor.show_pin(ui, "pin_login", "Enter 4-digit PIN")
            } else {
                self.factor.show(ui, "login", "Vault password")
            };
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ready = wait.is_zero() && if self.pin_login { self.factor.valid_pin() } else { !self.factor.secret().is_empty() };
            ui.add_space(4.0);
            let unlock = ui.add_enabled(ready,
                egui::Button::new(egui::RichText::new("Unlock").strong()
                    .color(if ready { palette.accent_text } else { palette.text_muted }))
                    .fill(if ready { palette.accent } else { palette.bg_button })
                    .rounding(egui::Rounding::same(10.0))
                    .min_size(egui::vec2(ui.available_width(), 38.0))
            ).clicked();
            let (restore, recovery) = ui.horizontal(|ui| {
                let width = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
                (
                    ui.add_enabled(ready && !self.pin_login, egui::Button::new("Restore backup").min_size(egui::vec2(width, 32.0))).clicked(),
                    ui.add(egui::Button::new("Use recovery key").min_size(egui::vec2(width, 32.0))).clicked(),
                )
            }).inner;
            if restore {
                self.submit(Action::Restore);
            } else if recovery {
                self.factor.clear();
                self.recovery = Some(Default::default());
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(460.0, 420.0)));
            } else if unlock || enter {
                self.submit(Action::Unlock);
            }
        });
        if self.pin_enabled {
            let label = if self.pin_login { "Use master password" } else { "Use PIN instead" };
            if ui.button(label).clicked() {
                self.factor.clear();
                self.pin_login = !self.pin_login;
            }
        }
    }

    fn frame(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
            self.factor.clear();
            if self.recovery.is_some() && self.waiting.is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            } else {
                self.recovery = None;
                self.waiting = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }
        egui::CentralPanel::default().frame(egui::Frame::none()
            .fill(crate::theme::ThemeMode::Dark.palette().bg_app)
            .inner_margin(egui::Margin::same(22.0))).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let width = ui.available_width().min(if self.restore.is_some() { 530.0 } else { 380.0 });
                ui.vertical_centered(|ui| {
                    ui.allocate_ui_with_layout(egui::vec2(width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(width);
                        self.draw(ui);
                    });
                });
            });
        });
        if self.waiting.is_some() {
            ctx.request_repaint_after(Duration::from_millis(75));
        }
    }
}

impl eframe::App for LockWindow {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.frame(ctx);
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::TextBuffer;
    use std::{
        fs,
        os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    };

    fn render(ctx: &egui::Context, ui: &mut LockWindow) {
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |frame| ui.draw(frame));
        });
    }

    const GOOD: &str = "disposable login fixture";

    fn profile() -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        let selected = || selected_root(Some(home.path().as_os_str()), None);
        let profile = home.path().join("server-launcher");
        let vault = profile.join(".launcher-vault");
        for dir in [&profile, &vault] {
            fs::DirBuilder::new().mode(0o700).create(dir).unwrap();
        }
        let plain = profile.join("servers.json");
        fs::write(&plain, b"this is not settings").unwrap();
        assert!(selected().is_none());
        let payload = super::super::storage_backup::prepare_credential_free_settings(
            br#"{"servers":[],"ssh_hosts":[],"theme":"dracula"}"#,
        )
        .unwrap();
        launcher_core::vault::Vault::create(&vault.join("settings.slvault"), GOOD, &payload)
            .unwrap();
        assert!(selected().is_none());
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(vault.join("active.v1"))
            .unwrap();

        home
    }

    fn finish(ctx: &egui::Context, prompt: &mut LockWindow) {
        let limit = Instant::now() + Duration::from_secs(60);
        while prompt.waiting.is_some() {
            assert!(Instant::now() < limit);
            render(ctx, prompt);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn startup_waits_for_authenticated_settings_and_never_uses_legacy_on_retry() {
        let home = profile();
        let plain = home.path().join("server-launcher/servers.json");
        let selected = || selected_root(Some(home.path().as_os_str()), None);
        let mut prompt = LockWindow::new(Some(selected().unwrap()), Default::default());
        let ctx = egui::Context::default();
        for (attempt, valid) in [("incorrect disposable input", false), (GOOD, true)] {
            prompt.factor.insert_text(attempt, 0);
            prompt.submit(Action::Unlock);
            assert!(prompt.factor.secret().is_empty());
            finish(&ctx, &mut prompt);
            assert_eq!(prompt.output.borrow().is_some(), valid);
            if !valid {
                assert_eq!(prompt.failures, 1);
                prompt.factor.insert_text(GOOD, 0);
                prompt.submit(Action::Unlock);
                assert!(
                    prompt.waiting.is_none(),
                    "backoff must prevent resubmission"
                );
                prompt.factor.clear();
                prompt.retry_at = Instant::now();
            }
        }
        assert!(
            selected().is_none(),
            "exclusive app session must survive handoff"
        );
        let active = prompt.output.take().unwrap();
        assert_eq!(active.config().unwrap().theme.as_deref(), Some("dracula"));
        assert_eq!(fs::read(plain).unwrap(), b"this is not settings");
        drop(active);
        assert!(selected().is_some());
        prompt.factor.insert_text(GOOD, 0);
        prompt.submit(Action::Restore);
        finish(&ctx, &mut prompt);
        assert!(prompt.restore.is_some());
        assert!(prompt.output.borrow().is_none());
        assert!(selected().is_none());
        drop(prompt);
        assert!(selected().is_some());
    }

    #[test]
    fn recovery_does_not_admit_until_a_fresh_password_login() {
        use crate::app::cold_close::input_fixture::{click, fill};
        use egui::{Event, RawInput, ViewportCommand, ViewportEvent, ViewportId};

        const NEW: &str = "different synthetic login password";
        let home = profile();
        let root = selected_root(Some(home.path().as_os_str()), None).unwrap();
        let ColdStartup::Active(mut owner) = ColdStartup::admit(&root, Some(GOOD)) else {
            panic!()
        };
        let proposal = owner.propose_recovery_key(home.path()).unwrap();
        let key = zeroize::Zeroizing::new(proposal.visible_key().unwrap().to_owned());
        owner
            .confirm_recovery_key(home.path(), proposal.hide(), &key, GOOD)
            .unwrap();
        drop(owner);

        let ctx = egui::Context::default();
        let mut prompt = LockWindow::new(Some(root.clone()), Default::default());
        let draw = |prompt: &mut LockWindow, events| {
            let output = ctx.run(
                RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(460.0, 420.0),
                    )),
                    ..Default::default()
                },
                |ctx| prompt.frame(ctx),
            );
            assert!(output.platform_output.copied_text.is_empty());
            output
        };
        fill(|e| draw(&mut prompt, e), "Vault password", GOOD);
        draw(
            &mut prompt,
            vec![
                Event::WindowFocused(false),
                Event::Paste(GOOD.into()),
                Event::WindowFocused(true),
            ],
        );
        assert!(prompt.factor.secret().is_empty());
        click(|e| draw(&mut prompt, e), "Use recovery key");
        fill(|e| draw(&mut prompt, e), "43-character recovery key", &key);
        click(|e| draw(&mut prompt, e), "Back to unlock");
        assert!(prompt.recovery.is_none() && prompt.factor.secret().is_empty());
        click(|e| draw(&mut prompt, e), "Use recovery key");
        for candidate in ["ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefg", key.as_str()] {
            fill(
                |e| draw(&mut prompt, e),
                "43-character recovery key",
                candidate,
            );
            fill(
                |e| draw(&mut prompt, e),
                "New password (at least 12 characters)",
                NEW,
            );
            fill(|e| draw(&mut prompt, e), "Repeat new password", NEW);
            click(|e| draw(&mut prompt, e), "Reset password");
            assert!(prompt.waiting.is_some() && prompt.factor.secret().is_empty());
            let mut close = RawInput::default();
            close
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .events
                .push(ViewportEvent::Close);
            let out = ctx.run(close, |ctx| prompt.frame(ctx));
            assert!(out.viewport_output[&ViewportId::ROOT]
                .commands
                .contains(&ViewportCommand::CancelClose));
            finish(&ctx, &mut prompt);
            assert!(prompt.output.borrow().is_none() && prompt.restore.is_none());
            if candidate != key.as_str() {
                assert!(
                    prompt.failures > 0 && prompt.retry_at > Instant::now() && !prompt.reset_done
                );
                prompt.retry_at = Instant::now();
            }
        }
        assert!(prompt.recovery.is_none() && prompt.reset_done);
        assert!(matches!(
            ColdStartup::admit(&root, Some(GOOD)),
            ColdStartup::Blocked(ColdStartupBlock::Authentication)
        ));
        fill(|e| draw(&mut prompt, e), "Vault password", NEW);
        click(|e| draw(&mut prompt, e), "Unlock");
        finish(&ctx, &mut prompt);
        assert!(prompt.output.take().unwrap().has_recovery_key());
        assert_eq!(
            fs::read(home.path().join("server-launcher/servers.json")).unwrap(),
            b"this is not settings"
        );
    }

    #[test]
    fn ordinary_startup_ignores_legacy_copies_and_preserves_aliases_and_parse_errors() {
        const CHILD: &str = "SL_TEST_DISPOSABLE_LEGACY_ROUTE";
        // Each mode is in a fresh child with a fixture-only HOME; never
        // mutate the test runner's ambient paths or start a desktop.
        if let Some(mode) = std::env::var_os(CHILD) {
            let path = ConfigFile::default_path();
            let access = LegacyAccess::reserve(&path).unwrap();
            let admission = desktop(Ok(access), true).unwrap().unwrap();
            assert!(admission.settings.storage.is_legacy());
            assert_eq!(admission.settings.path, path);
            if mode == "missing" {
                assert!(admission.lease.is_none());
                assert!(admission.settings.config.theme.is_none());
                assert!(!path.parent().unwrap().exists());
            } else {
                let directory = fs::File::open(path.parent().unwrap()).unwrap();
                assert!(directory.try_lock().is_err());
                if mode == "corrupt" {
                    assert!(admission.settings.load_error.is_some());
                    assert_eq!(fs::read(path).unwrap(), b"invalid json");
                } else {
                    assert_eq!(admission.settings.config.theme.as_deref(), Some("gtk4"));
                }
                drop(admission);
                directory.try_lock().unwrap();
            }
            return;
        }
        use std::os::unix::fs::symlink;
        for mode in ["missing", "alias", "corrupt"] {
            let home = tempfile::tempdir().unwrap();
            let root = home.path().join("custom");
            let cwd = home.path().join("clone/empty");
            fs::create_dir_all(&cwd).unwrap();
            fs::write(
                home.path().join("servers.json"),
                br#"{"servers":[],"theme":"dracula"}"#,
            )
            .unwrap();
            for fallback in [cwd.join("servers.json"), cwd.join("../servers.json")] {
                fs::write(fallback, br#"{"servers":[],"theme":"dracula"}"#).unwrap();
            }
            if mode != "missing" {
                let real = home.path().join("actual");
                let profile = real.join("server-launcher");
                fs::create_dir_all(&profile).unwrap();
                symlink(real, &root).unwrap();
                let source = if mode == "corrupt" {
                    "invalid json"
                } else {
                    r#"{"servers":[],"theme":"gtk4"}"#
                };
                fs::write(profile.join("servers.json"), source).unwrap();
            }
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("ordinary_startup_ignores_legacy_copies_and_preserves_aliases_and_parse_errors")
                .current_dir(cwd)
                .env_clear()
                .env("HOME", home.path())
                .env("XDG_CONFIG_HOME", &root)
                .env(CHILD, mode)
                .output()
                .unwrap();
            assert!(
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
                "failed: {mode}"
            );
        }
    }
}
