//! Linux desktop gate. A protected profile never enters the legacy
//! constructor or starts logging, scanning, services or scripts before login.
use super::{
    protected_restore::ColdRestorePanel,
    storage_backup::cold_startup::{ColdStartup, ColdStartupBlock, ProtectedStartup},
    ConfigFile, StartupSettings,
};
use launcher_core::vault::profile::{ConfigRoot, ConfigRootResolution, LegacyAccess};
use std::{
    cell::RefCell,
    io,
    rc::Rc,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

#[path = "../../../shared/ui_kit/secret_field.rs"]
mod secret_field;
use secret_field::SecretField;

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
    let accepted = Rc::new(RefCell::new(None));
    let output = accepted.clone();
    // Do not load persisted desktop state into the lock window or keep
    // form/widget state on disk. The private directory is temporary.
    let scratch = tempfile::tempdir().map_err(error)?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([430.0, 260.0])
            .with_min_inner_size([310.0, 200.0]),
        persist_window: false,
        persistence_path: Some(scratch.path().join("gate.ron")),
        ..Default::default()
    };
    let authority = root.clone();
    eframe::run_native(
        "Unlock Server Launcher",
        options,
        Box::new(move |_| {
            Ok(Box::new(LockWindow {
                root: authority,
                output,
                factor: Default::default(),
                waiting: None,
                restore: None,
                failures: 0,
                retry_at: Instant::now(),
            }))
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

#[derive(Clone, Copy)]
enum Action {
    Unlock,
    Restore,
}

struct LockWindow {
    root: Option<Arc<ConfigRoot>>,
    output: Rc<RefCell<Option<Box<ProtectedStartup>>>>,
    factor: SecretField,
    waiting: Option<(Action, mpsc::Receiver<ColdStartup>)>,
    restore: Option<ColdRestorePanel>,
    failures: u32,
    retry_at: Instant,
}

impl LockWindow {
    fn submit(&mut self, ctx: &egui::Context, action: Action) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if self.waiting.is_some()
            || Instant::now() < self.retry_at
            || self.factor.secret().is_empty()
        {
            return;
        }
        let factor = std::mem::take(&mut self.factor);
        let (tx, rx) = mpsc::sync_channel(1);
        let repaint = ctx.clone();
        if std::thread::Builder::new()
            .name("Vault login".into())
            .spawn(move || {
                let result = ColdStartup::admit(&root, Some(factor.secret()));
                drop(factor);
                let _ = tx.send(result);
                repaint.request_repaint();
            })
            .is_ok()
        {
            self.waiting = Some((action, rx));
        } else {
            self.root = None;
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if let Some(panel) = &mut self.restore {
            panel.show(ui);
            return;
        }
        ui.heading("Server Launcher");
        if let Some((action, rx)) = &self.waiting {
            match rx.try_recv() {
                Ok(ColdStartup::Active(active)) => {
                    let action = *action;
                    self.waiting = None;
                    match action {
                        Action::Unlock => {
                            self.output.replace(Some(active));
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        Action::Restore => {
                            // Transfer the sole session to cold review. No
                            // LauncherApp or autostart worker ever sees it.
                            self.restore = Some(ColdRestorePanel::select(active));
                            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                                570.0, 490.0,
                            )));
                            ctx.request_repaint();
                        }
                    }
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.label("Unlocking…");
                    ui.spinner();
                    return;
                }
                Ok(ColdStartup::Blocked(ColdStartupBlock::Authentication)) => {
                    self.waiting = None;
                    self.failures = (self.failures + 1).min(6);
                    self.retry_at = Instant::now() + Duration::from_secs(1 << (self.failures - 1));
                }
                _ => {
                    self.waiting = None;
                    self.root = None;
                }
            }
        }
        if self.root.is_none() {
            ui.label("The protected profile is busy, incomplete or unavailable. Close other launchers and check the profile before reopening. No legacy settings were loaded.");
            if ui.button("Close").clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        ui.label("Unlock your encrypted settings to continue.");
        let field = self.factor.show(ui, "login", "Vault password");
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let wait = self.retry_at.saturating_duration_since(Instant::now());
        if self.failures > 0 {
            ui.label("Could not unlock this vault.");
        }
        if !wait.is_zero() {
            ui.label(format!("Try again in {} seconds.", wait.as_secs() + 1));
            ctx.request_repaint_after(wait.min(Duration::from_secs(1)));
        }
        let ready = wait.is_zero() && !self.factor.secret().is_empty();
        ui.horizontal_wrapped(|ui| {
            let unlock = ui.add_enabled(ready, egui::Button::new("Unlock")).clicked();
            if ui
                .add_enabled(ready, egui::Button::new("Restore backup"))
                .clicked()
            {
                self.submit(&ctx, Action::Restore);
            } else if unlock || enter {
                self.submit(&ctx, Action::Unlock);
            }
        });
    }
}

impl eframe::App for LockWindow {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
            self.factor.clear();
            self.waiting = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if !ctx.input(|i| i.focused) {
            self.factor.clear();
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.draw(ui));
        });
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

    #[test]
    fn startup_waits_for_authenticated_settings_and_never_uses_legacy_on_retry() {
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
        let good = "disposable login fixture";
        launcher_core::vault::Vault::create(&vault.join("settings.slvault"), good, &payload)
            .unwrap();
        assert!(selected().is_none());
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(vault.join("active.v1"))
            .unwrap();

        let mut prompt = LockWindow {
            root: Some(selected().unwrap()),
            output: Default::default(),
            factor: Default::default(),
            waiting: None,
            restore: None,
            failures: 0,
            retry_at: Instant::now(),
        };
        let ctx = egui::Context::default();
        for (attempt, valid) in [("incorrect disposable input", false), (good, true)] {
            prompt.factor.insert_text(attempt, 0);
            prompt.submit(&ctx, Action::Unlock);
            assert!(prompt.factor.secret().is_empty());
            let limit = Instant::now() + Duration::from_secs(60);
            while prompt.waiting.is_some() {
                assert!(Instant::now() < limit);
                render(&ctx, &mut prompt);
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(prompt.output.borrow().is_some(), valid);
            if !valid {
                assert_eq!(prompt.failures, 1);
                prompt.factor.insert_text(good, 0);
                prompt.submit(&ctx, Action::Unlock);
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
        prompt.factor.insert_text(good, 0);
        prompt.submit(&ctx, Action::Restore);
        let limit = Instant::now() + Duration::from_secs(60);
        while prompt.waiting.is_some() {
            assert!(Instant::now() < limit);
            render(&ctx, &mut prompt);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(prompt.restore.is_some());
        assert!(prompt.output.borrow().is_none());
        assert!(selected().is_none());
        drop(prompt);
        assert!(selected().is_some());
    }

    #[test]
    fn ordinary_startup_preserves_first_run_aliases_and_parse_errors() {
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
                assert_eq!(admission.settings.config.theme.as_deref(), Some("dracula"));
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
                .arg("ordinary_startup_preserves_first_run_aliases_and_parse_errors")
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
