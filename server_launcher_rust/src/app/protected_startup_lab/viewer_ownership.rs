//! Drive the normal selected-host action without opening a device connection.
use super::{
    admit, blocked, private_dir, publish_fixture, require, LauncherApp, StartupSettings, FACTOR,
};
use crate::app::{storage_backup::cold_startup::LabTrustApproval, AppSettingsStorage};
use crate::remote_desktop::{credentials::DesktopProtocol, session::lab_owner};
use eframe::egui;
use std::{
    cell::{Cell, RefCell},
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    process::Command,
    rc::Rc,
    time::{Duration, Instant},
};

const PROFILE: &[u8] = br#"{
    "servers": [],
    "ssh_hosts": [{
        "id": "owned-rdp-lab", "name": "Synthetic direct RDP", "host": "certificate.invalid",
        "rdp": {"enabled": true, "clipboard": "off"}
    }],
    "theme": "dark", "journal_refresh_interval": 17
}"#;

pub(super) fn run() -> Result<(), Box<dyn std::error::Error>> {
    let scenario = match std::env::var("SERVER_LAUNCHER_LAB_TRUST_CASE").as_deref() {
        Ok("deny") => Scenario::Deny,
        Ok("stale") => Scenario::Stale,
        Ok("write-failed") => Scenario::WriteFailed,
        Ok("approve") | Err(_) => Scenario::Approve,
        _ => return Err(io::Error::other("Unknown protected viewer lab case.").into()),
    };
    let denied = Command::new(std::env::current_exe()?)
        .args(["--remote-session-stdin", lab_owner::ID, "RDP"])
        .env_remove("SL_VIEWER_LAB_CONTROL_FD")
        .output()?;
    require(
        !denied.status.success()
            && String::from_utf8_lossy(&denied.stderr).contains("lab selection refused"),
        "Standalone startup escaped the owned viewer check.",
    )?;
    let temp = tempfile::Builder::new()
        .prefix("server-launcher-viewer-lab.")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")?;
    let config = temp.path().join("config");
    let profile = config.join("server-launcher");
    private_dir(&config)?;
    private_dir(&profile)?;
    let legacy = profile.join("servers.json");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&legacy)?
        .write_all(PROFILE)?;
    publish_fixture(&config)?;
    let active = admit(&config, FACTOR).map_err(blocked)?;
    let encrypted = profile.join(".launcher-vault/settings.slvault");
    let original = fs::read(&encrypted)?;
    let startup =
        StartupSettings::from_protected(legacy.clone(), active).map_err(io::Error::other)?;
    let result = Rc::new(Cell::new(false));
    let seen = result.clone();
    let drift = Rc::new(RefCell::new(None));
    let drifted = drift.clone();
    let evidence = encrypted.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([380.0, 130.0]),
        persist_window: false,
        persistence_path: Some(temp.path().join("lab-window-state.ron")),
        ..Default::default()
    };
    eframe::run_native(
        "Server Launcher owned RDP fixture",
        options,
        Box::new(move |cc| {
            let mut app = LauncherApp::new(cc, startup);
            let host = app
                .ssh_hosts
                .iter()
                .find(|host| host.id == lab_owner::ID)
                .ok_or_else(|| io::Error::other("No saved synthetic RDP host."))?
                .clone();
            let mut unsaved = host.clone();
            unsaved.host = "not-the-owned-fixture.invalid".into();
            app.open_remote_desktop(&cc.egui_ctx, &unsaved, DesktopProtocol::Rdp);
            require(
                app.desktop_sessions.idle_for_close(),
                "An unsaved endpoint spawned a viewer.",
            )?;
            app.open_remote_desktop(&cc.egui_ctx, &host, DesktopProtocol::Vnc);
            require(
                app.desktop_sessions.idle_for_close(),
                "An unsupported protocol spawned a viewer.",
            )?;
            app.open_remote_desktop(&cc.egui_ctx, &host, DesktopProtocol::Rdp);
            require(
                !app.desktop_sessions.idle_for_close(),
                "The actual host action did not own a child.",
            )?;
            require(
                app.begin_cold_close(&cc.egui_ctx).is_err(),
                "Cold close accepted a live viewer.",
            )?;
            Ok(Box::new(Frame {
                app,
                host,
                phase: Phase::Bootstrap,
                seen,
                since: Instant::now(),
                scenario,
                review_exercised: false,
                drift: drifted,
                encrypted: evidence,
            }))
        }),
    )?;
    require(
        result.get(),
        "The lab did not certify child readiness, focus and graceful retirement.",
    )?;
    let current = fs::read(encrypted)?;
    let owner = admit(&config, FACTOR).map_err(blocked)?;
    let host = owner
        .config()
        .and_then(|config| config.ssh_hosts.first())
        .ok_or_else(|| io::Error::other("The synthetic profile did not reopen."))?;
    let pin = owner.lab_saved_rdp_pin(host);
    let expected = lab_owner::expected_pin();
    require(
        fs::read(legacy)? == PROFILE,
        "The synthetic legacy profile changed.",
    )?;
    require(
        match scenario {
            Scenario::Approve => current != original && pin.as_deref() == Some(expected.as_str()),
            Scenario::Stale => {
                drift.borrow().as_ref() == Some(&current) && current != original && pin.is_none()
            }
            _ => current == original && pin.is_none(),
        },
        "Durable profile verification disagreed with the synthetic verdict.",
    )?;
    println!("Protected viewer lab ({scenario:?}): verified actual host selection, authenticated TLS trust decision and continuation witness, owned child focus, and graceful EOF retirement. No network or credentials were used.");
    Ok(())
}

#[derive(Debug)]
enum Phase {
    Bootstrap,
    Focus,
    Retire,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scenario {
    Approve,
    Deny,
    Stale,
    WriteFailed,
}

struct Frame {
    app: LauncherApp,
    host: crate::config::SshRemoteHost,
    phase: Phase,
    since: Instant,
    seen: Rc<Cell<bool>>,
    scenario: Scenario,
    review_exercised: bool,
    drift: Rc<RefCell<Option<Vec<u8>>>>,
    encrypted: std::path::PathBuf,
}

impl eframe::App for Frame {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if let (Some(job), Some(trust), AppSettingsStorage::Protected(owner)) = (
            self.app.desktop_sessions.take_lab_pin_job(),
            &mut self.app.lab_rdp_trust,
            &mut self.app.settings_storage,
        ) {
            let reply = trust.respond(owner, job.request, |owner, shown| {
                let expected = lab_owner::expected_pin();
                if shown != expected {
                    return LabTrustApproval::Deny;
                }
                self.review_exercised = true;
                match self.scenario {
                    Scenario::Approve => LabTrustApproval::Confirm(expected),
                    Scenario::Deny => LabTrustApproval::Deny,
                    Scenario::WriteFailed => LabTrustApproval::FaultAfterConfirmation(expected),
                    Scenario::Stale => {
                        if let Some(settings) = owner.config().cloned() {
                            if owner.save(&settings).is_ok() {
                                *self.drift.borrow_mut() = fs::read(&self.encrypted).ok();
                            }
                        }
                        LabTrustApproval::Confirm(expected)
                    }
                }
            });
            let _ = job.reply.try_send(reply);
        }
        let (ready, focused, exit) = self.app.desktop_sessions.lab_readback();
        let tls = self.app.desktop_sessions.lab_tls_verdict();
        if self.since.elapsed() >= Duration::from_secs(8) {
            eprintln!(
                "Protected RDP lab: timed out in {:?} (ready: {ready}, focus: {focused}, trust: {tls:?}, graceful exit: {exit:?}).",
                self.phase
            );
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        match self.phase {
            Phase::Bootstrap if ready => {
                self.app
                    .open_remote_desktop(ctx, &self.host, DesktopProtocol::Rdp);
                self.phase = Phase::Focus;
            }
            Phase::Focus if focused && tls.is_some() => {
                self.app.desktop_sessions.close_host(lab_owner::ID);
                self.phase = Phase::Retire;
            }
            Phase::Retire if self.app.desktop_sessions.idle_for_close() => {
                self.seen.set(
                    self.review_exercised
                        && tls == Some(self.scenario == Scenario::Approve)
                        && self.app.desktop_sessions.lab_readback().2 == Some(true),
                );
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            _ => {}
        }
        ctx.request_repaint_after(Duration::from_millis(15));
    }
    fn persist_egui_memory(&self) -> bool {
        false
    }
}
