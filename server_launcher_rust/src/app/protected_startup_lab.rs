//! Development-only native smoke, never an entry to a real profile.

use super::{
    storage_backup::{
        cold_startup::{ColdStartup, ColdStartupBlock},
        prepare_credential_free_settings,
    },
    LauncherApp, ProtectedStartup, StartupSettings, ThemeMode,
};
use eframe::egui;
use launcher_core::vault::profile::{
    ConfigRoot, ConfigRootResolution, ProfileTransitionIntent, ProfileTransitionLease,
};
use std::{
    cell::Cell,
    env,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{symlink, DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
    rc::Rc,
};

const FACTOR: &str = "disposable native synthetic settings only";
const FIXTURE: &[u8] =
    br#"{"servers":[],"ssh_hosts":[],"theme":"dark","journal_refresh_interval":17}"#;
mod args;
mod cold_close;
mod first_protection;
mod lock;
mod restore;
mod viewer_ownership;
mod viewer_direct;

pub(crate) fn run() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let askpass = env::var_os("SERVER_LAUNCHER_ASKPASS_HOST").is_some();
    if env::var_os(crate::remote_desktop::session::protected_direct::AUTH_FD).is_some() {
        if askpass || !crate::remote_desktop::rdp::launch_fixture::active() {
            return Err(io::Error::other("The disposable protected RDP case is not active.").into());
        }
        launcher_core::disable_process_dumps()?;
        crate::run_owned_protected_viewer()?;
        return Ok(());
    }
    if !askpass && arguments.first().is_some_and(|arg| arg == "--remote-session-stdin") {
        launcher_core::disable_process_dumps()?;
        return crate::remote_desktop::session::lab_owner::child(&arguments).map_err(Into::into);
    }
    let mode = args::mode(
        arguments.into_iter(),
        askpass,
    )
    .ok_or_else(|| io::Error::other(
        "Lab accepts one exact startup, restore or lock lab flag, not helper or other arguments.",
    ))?;
    launcher_core::disable_process_dumps()?;
    match mode {
        args::Mode::Lock => return lock::run(),
        args::Mode::Restore => return restore::run(false),
        args::Mode::RestoreAutomatic => return restore::run(true),
        args::Mode::Startup if env::var_os("SERVER_LAUNCHER_LAB_CASE").is_some_and(|case| case == "viewer-ownership") =>
            return viewer_ownership::run(),
        args::Mode::Startup if crate::remote_desktop::rdp::launch_fixture::active() => return viewer_direct::run(),
        args::Mode::Startup => {}
    }
    let home = tempfile::Builder::new()
        .prefix("server-launcher-native-lab.")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")?;
    let config_home = home.path().join("config");
    private_dir(&config_home)?;
    let profile = config_home.join("server-launcher");
    let legacy = profile.join("servers.json");
    let vault = profile.join(".launcher-vault");
    let encrypted = vault.join("settings.slvault");
    let marker = vault.join("active.v1");

    require(
        matches!(
            admit(&home.path().join("absent"), FACTOR),
            Err(ColdStartupBlock::Storage)
        ) && matches!(admit(&config_home, FACTOR), Err(ColdStartupBlock::Storage)),
        "Missing or inactive profile must not start the lab app.",
    )?;
    let alias = home.path().join("aliased");
    symlink(&config_home, &alias)?;
    require(
        matches!(admit(&alias, FACTOR), Err(ColdStartupBlock::Storage)),
        "Aliased profile falsely admitted.",
    )?;
    let damaged = home.path().join("damaged");
    private_dir(&damaged)?;
    private_dir(&damaged.join("server-launcher"))?;
    private_dir(&damaged.join("server-launcher/.launcher-vault"))?;
    require(
        matches!(admit(&damaged, FACTOR), Err(ColdStartupBlock::Storage)),
        "Incomplete profile falsely admitted.",
    )?;

    private_dir(&profile)?;
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&legacy)?
        .write_all(FIXTURE)?;
    let first_protection = first_protection::review_and_publish(&config_home, &legacy)?;
    require(
        matches!(
            admit(&config_home, "wrong synthetic factor"),
            Err(ColdStartupBlock::Authentication)
        ),
        "Wrong factor falsely admitted.",
    )?;
    let identity = fs::metadata(&encrypted)?.ino();
    let marker_identity = fs::metadata(&marker)?.ino();
    let startup = StartupSettings::from_protected(
        legacy.clone(),
        admit(&config_home, FACTOR).map_err(blocked)?,
    )
    .map_err(io::Error::other)?;

    // eframe persistence is confined to the owned fixture as well. The
    // launcher app itself never starts logging or its normal frame workers.
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([380.0, 130.0]),
        persist_window: false,
        persistence_path: Some(home.path().join("lab-window-state.ron")),
        ..Default::default()
    };
    let frame_seen = Rc::new(Cell::new(false));
    let seen = frame_seen.clone();
    eframe::run_native(
        "Server Launcher synthetic startup",
        options,
        Box::new(move |cc| {
            let mut app = LauncherApp::new(cc, startup);
            require(
                !app.settings_storage.is_legacy() && app.theme == ThemeMode::Dark,
                "LauncherApp did not initialize from authenticated settings.",
            )?;
            require(
                app.services.is_empty() && !app.app_autostart && app.script_executions.is_empty(),
                "Lab auto-started an application resource.",
            )?;
            app.theme = ThemeMode::Dracula;
            require(
                app.begin_cold_close(&cc.egui_ctx).is_err() && !app.closing_for_lock(),
                "Cold close accepted an unsaved setting.",
            )?;
            require(
                app.try_persist_config(),
                "The actual protected save dispatcher refused the synthetic save.",
            )?;
            let (release, gate) = std::sync::mpsc::channel::<()>();
            launcher_core::runtime_work::spawn(move || { let _ = gate.recv(); });
            require(
                app.begin_cold_close(&cc.egui_ctx).is_err() && !app.closing_for_lock(),
                "Cold close accepted a live task.",
            )?;
            release.send(())?;
            Ok(Box::new(OneFrame { app, seen, start: std::time::Instant::now() }))
        }),
    )?;

    require(
        matches!(admit(&config_home, FACTOR), Err(ColdStartupBlock::Authentication)),
        "The old password unlocked the closed session.",
    )?;
    let fresh = admit(&config_home, cold_close::UPDATED).map_err(blocked)?;
    require(
        frame_seen.get()
            && fresh.has_recovery_key()
            && fresh.config().and_then(|cfg| cfg.theme.as_deref()) == Some("dracula")
            && fs::read(&legacy)? == FIXTURE
            && fs::metadata(&encrypted)?.ino() != identity
            && fs::metadata(&marker)?.ino() == marker_identity
            && !vault.join(".settings-save-pending").exists(),
        "Native frame/save/fresh encrypted reopen did not match the fixture.",
    )?;
    first_protection.verify_after_rotation(&legacy, cold_close::UPDATED)?;
    println!("Protected startup lab: rejected unsafe and wrong-factor starts; native LauncherApp rejected unsaved and busy exits, confirmed the recovery key, changed the password, verified retirement and reopened with only the new password; legacy unchanged.");
    Ok(())
}

fn private_dir(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new().mode(0o700).create(path)
}

fn publish_fixture(path: &Path) -> io::Result<()> {
    // This descriptor comes from the internally created TempDir only.
    let root = File::open(path)?;
    root.try_lock().map_err(io::Error::from)?;
    let reserve =
        ProfileTransitionLease::try_acquire(&root, ProfileTransitionIntent::ReserveActivation)?;
    reserve
        .pin_legacy_source(&root)?
        .stage_activation(&root, FACTOR, prepare_credential_free_settings)
        .map_err(io::Error::other)?
        .publish(&root, FACTOR)
        .map_err(io::Error::other)?;
    reserve.promote(&root)?;
    Ok(())
}

fn admit(path: &Path, factor: &str) -> Result<Box<ProtectedStartup>, ColdStartupBlock> {
    let Ok(ConfigRootResolution::Resolved(root)) =
        ConfigRoot::resolve(Some(path.as_os_str()), None)
    else {
        return Err(ColdStartupBlock::Storage);
    };
    match ColdStartup::admit(&root, Some(factor)) {
        ColdStartup::Active(startup) => Ok(startup),
        ColdStartup::Blocked(reason) => Err(reason),
        ColdStartup::Inactive(_) => Err(ColdStartupBlock::Storage),
    }
}

fn blocked(reason: ColdStartupBlock) -> io::Error {
    io::Error::other(format!("Synthetic protected startup blocked: {reason:?}"))
}

fn require(good: bool, message: &'static str) -> io::Result<()> {
    if good {
        Ok(())
    } else {
        Err(io::Error::other(message))
    }
}

struct OneFrame {
    // Keep the actual app and its leases until the native event loop exits.
    app: LauncherApp,
    start: std::time::Instant,
    seen: Rc<Cell<bool>>,
}

impl eframe::App for OneFrame {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        use std::time::Duration;
        if self.start.elapsed() > Duration::from_secs(8) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if !self.app.closing_for_lock() {
            if !launcher_core::runtime_work::idle() {
                ctx.request_repaint_after(Duration::from_millis(10));
                return;
            }
            cold_close::exercise(&mut self.app);
        }
        // Exercise the actual early-return frame, not a simulated receipt.
        eframe::App::update(&mut self.app, ctx, _frame);
        self.seen.set(self.app.cold_close.complete);
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }
}
