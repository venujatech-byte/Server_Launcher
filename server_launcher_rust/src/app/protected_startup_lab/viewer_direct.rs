//! Run the actual protected host action, owned child, viewer and IronRDP
//! connection handlers against an anonymous synthetic transport only.
use super::{
    admit, blocked, private_dir, publish_fixture, require, LauncherApp, StartupSettings, FACTOR,
};
use crate::{
    app::AppSettingsStorage,
    remote_desktop::{
        credentials::DesktopProtocol,
        rdp::launch_fixture as fixture,
        session::protected_direct::{PinReply, PinRequest},
        trust::{LegacyPinStore, PinStore},
    },
};
use eframe::egui;
use std::{
    cell::Cell,
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    rc::Rc,
    time::{Duration, Instant},
};

const PROFILE: &[u8] = br#"{"servers":[],"ssh_hosts":[{"id":"direct-runtime-lab","name":"Protected direct specimen","host":"certificate.invalid","rdp":{"enabled":true,"username":"fixture-account","domain":"fixture-domain","clipboard":"off","auto_reconnect":false}}]}"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Approve,
    Enroll,
    LegacyOnly,
    Cancel,
    Mismatch,
    Stale,
    StaleReview,
    SaveFailed,
    Replace,
    ReplaceStale,
    ReplaceSaveFailed,
    WrongHost,
}

impl Case {
    fn starts_pinned(self) -> bool {
        matches!(
            self,
            Self::Approve | Self::Stale | Self::WrongHost
        ) || self.changed_certificate()
    }
    fn changed_certificate(self) -> bool {
        matches!(self, Self::Mismatch | Self::Replace | Self::ReplaceStale | Self::ReplaceSaveFailed)
    }
    fn updates_pin(self) -> bool {
        matches!(self, Self::Enroll | Self::Replace)
    }
    fn changes_revision(self) -> bool {
        self.updates_pin() || matches!(self, Self::Stale | Self::StaleReview | Self::ReplaceStale)
    }
}

pub(super) fn run() -> Result<(), Box<dyn std::error::Error>> {
    fixture::reserve_child_display()?;
    let case = match std::env::var("SL_DIRECT_FIXTURE_CASE").as_deref() {
        Err(_) | Ok("approve") => Case::Approve,
        Ok("enroll") => Case::Enroll,
        Ok("legacy-only") => Case::LegacyOnly,
        Ok("cancel") => Case::Cancel,
        Ok("mismatch") => Case::Mismatch,
        Ok("stale") => Case::Stale,
        Ok("stale-review") => Case::StaleReview,
        Ok("save-failed") => Case::SaveFailed,
        Ok("replace") => Case::Replace,
        Ok("replace-stale") => Case::ReplaceStale,
        Ok("replace-save-failed") => Case::ReplaceSaveFailed,
        Ok("wrong-host") => Case::WrongHost,
        _ => return Err(io::Error::other("Unknown disposable direct-RDP case.").into()),
    };
    let temp = tempfile::Builder::new()
        .prefix("server-launcher-direct-runtime.")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")?;
    let config = temp.path().join("config");
    let profile = config.join("server-launcher");
    private_dir(&config)?;
    private_dir(&profile)?;
    let legacy = profile.join("servers.json");
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&legacy)?
        .write_all(PROFILE)?;
    publish_fixture(&config)?;
    let mut owner = admit(&config, FACTOR).map_err(blocked)?;
    let host = owner
        .config()
        .and_then(|config| config.ssh_hosts.first())
        .cloned()
        .ok_or_else(|| io::Error::other("The direct specimen is missing."))?;
    let pin = if case.changed_certificate() { fixture::previous_fingerprint() }
        else { fixture::fingerprint() };
    if case == Case::LegacyOnly {
        LegacyPinStore::new(&legacy, &host).persist(&pin)?;
    } else if case.starts_pinned() {
        owner
            .seed_direct_runtime_fixture_pin(&config, &host, &pin)
            .map_err(io::Error::other)?;
    }
    let encrypted = profile.join(".launcher-vault/settings.slvault");
    let before = fs::read(&encrypted)?;
    let readback = Rc::new(Cell::new(false));
    let seen = readback.clone();
    let settings =
        StartupSettings::from_protected(legacy.clone(), owner).map_err(io::Error::other)?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([500.0, 240.0]),
        persist_window: false,
        persistence_path: Some(temp.path().join("fixture-window.ron")),
        ..Default::default()
    };
    let mut selected = host.clone();
    if case == Case::WrongHost {
        selected.host = "different.invalid".into();
    }
    eframe::run_native(
        "Server Launcher direct RDP fixture",
        options,
        Box::new(move |cc| {
            let mut app = LauncherApp::new(cc, settings);
            app.open_remote_desktop(&cc.egui_ctx, &selected, DesktopProtocol::Rdp);
            if case == Case::WrongHost {
                require(
                    app.desktop_sessions.idle_for_close()
                        && app.import_status_msg.as_ref().is_some_and(|status| {
                            status.0.contains("exact saved, unlocked host profile")
                        }),
                    "An unsaved wrong host spawned a child or bypassed the exact profile check.",
                )?;
            } else {
                require(
                    !app.desktop_sessions.idle_for_close(),
                    "The real host action did not own a child.",
                )?;
                require(
                    app.begin_cold_close(&cc.egui_ctx).is_err(),
                    "Cold close accepted an owned child.",
                )?;
            }
            Ok(Box::new(Frame {
                app,
                host: selected,
                case,
                seen,
                since: Instant::now(),
                focus: false,
                retirement: false,
                requests: 0,
                drifted: false,
                saved: 0,
            }))
        }),
    )?;
    fixture::release_unused_child_display();
    require(
        readback.get(),
        "The real protected viewer scenario was not certified.",
    )?;
    require(
        fs::read(&legacy)? == PROFILE,
        "The synthetic legacy settings changed.",
    )?;
    let after = fs::read(encrypted)?;
    require(
        case.changes_revision() == (before != after),
        "The synthetic protected generation changed unexpectedly.",
    )?;
    let reopened = admit(&config, FACTOR).map_err(blocked)?;
    let expected_pin = if case.updates_pin() { Some(fixture::fingerprint()) }
        else { case.starts_pinned().then_some(pin) };
    require(
        reopened.lab_saved_rdp_pin(&host) == expected_pin,
        "The synthetic encrypted pin changed unexpectedly.",
    )?;
    println!("Protected direct viewer ({case:?}): normal launcher and owned child outcome verified. No TCP or login bytes.");
    Ok(())
}

struct Frame {
    app: LauncherApp,
    host: crate::config::SshRemoteHost,
    case: Case,
    seen: Rc<Cell<bool>>,
    since: Instant,
    focus: bool,
    retirement: bool,
    requests: usize,
    drifted: bool,
    saved: usize,
}

impl eframe::App for Frame {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if self.case == Case::WrongHost {
            self.seen.set(self.app.desktop_sessions.idle_for_close());
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if let AppSettingsStorage::Protected(owner) = &mut self.app.settings_storage {
            self.app
                .desktop_sessions
                .serve_protected_direct(|binding, request, admission| {
                    self.requests += 1;
                    if (self.case == Case::Stale && self.requests == 3)
                        || (matches!(self.case, Case::StaleReview | Case::ReplaceStale)
                            && matches!(&request, PinRequest::Confirm(_)))
                    {
                        let Some(config) = owner.config().cloned() else {
                            return PinReply::Denied;
                        };
                        self.drifted = owner.save(&config).is_ok();
                        // The real validator must independently refuse the old generation.
                    }
                    let outcome = owner.serve_direct_rdp_review(binding, request, admission);
                    if matches!(&outcome, PinReply::Saved) {
                        self.saved += 1;
                    }
                    outcome
                });
        }
        let trace = self.app.desktop_sessions.protected_direct_fixture_trace();
        let count = |needle: &str| trace.iter().filter(|item| item.as_str() == needle).count();
        if !self.focus && count("retry") == 1 {
            self.focus = true;
            self.app
                .open_remote_desktop(ctx, &self.host, DesktopProtocol::Rdp);
        }
        if self.case.updates_pin() && count("gate") > 0 && self.saved != 1 {
            eprintln!("A trust review login gate was reached before the owner's durable save.");
            self.app.desktop_sessions.close_host(fixture::ID);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let outcome = match self.case {
            Case::Approve => {
                count("done") == 1
                    && count("gate") == 2
                    && count("dial") == 2
                    && count("reconnect") == 1
                    && count("peer-closed") == 2
                    && self.requests == 5
                    && count("vault-review") == 0
                    && count("focus") == 1
                    && count("retry") == 1
            }
            Case::Enroll => {
                count("done") == 1
                    && count("gate") == 2
                    && count("dial") == 3
                    && count("peer-closed") == 3
                    && count("reconnect") == 1
                    && count("vault-review") == 1
                    && count("focus") == 1
                    && count("retry") == 1
                    && self.requests == 8
                    && self.saved == 1
            }
            Case::LegacyOnly | Case::Cancel => {
                count("declined") == 1
                    && count("gate") == 0
                    && count("dial") == 1
                    && count("peer-closed") == 1
                    && count("vault-review") == 1
                    && count("retry") == 0
                    && self.requests == 3
                    && self.saved == 0
            }
            Case::Mismatch => {
                count("declined") == 1
                    && count("gate") == 0
                    && count("dial") == 1
                    && count("peer-closed") == 1
                    && count("vault-review") == 1
                    && count("retry") == 1
                    && self.requests == 4
                    && self.saved == 0
            }
            Case::Replace => {
                count("done") == 1
                    && count("gate") == 2
                    && count("dial") == 2
                    && count("peer-closed") == 2
                    && count("reconnect") == 1
                    && count("vault-review") == 1
                    && count("focus") == 1
                    && count("retry") == 1
                    && self.requests == 7
                    && self.saved == 1
            }
            Case::ReplaceStale | Case::ReplaceSaveFailed => {
                count("stale") == 1
                    && count("gate") == 0
                    && count("dial") == 1
                    && count("peer-closed") == 1
                    && count("vault-review") == 1
                    && count("retry") == 1
                    && self.requests == 4
                    && self.saved == 0
                    && self.drifted == (self.case == Case::ReplaceStale)
            }
            Case::Stale => {
                count("stale") == 1
                    && count("gate") == 0
                    && count("dial") == 1
                    && count("peer-closed") == 1
                    && self.requests == 3
                    && self.drifted
                    && count("vault-review") == 0
            }
            Case::StaleReview | Case::SaveFailed => {
                count("stale") == 1
                    && count("gate") == 0
                    && count("dial") == 1
                    && count("peer-closed") == 1
                    && count("vault-review") == 1
                    && count("retry") == 0
                    && self.requests == 3
                    && self.saved == 0
                    && self.drifted == (self.case == Case::StaleReview)
            }
            Case::WrongHost => unreachable!(),
        };
        if !self.retirement && outcome {
            self.app.desktop_sessions.close_host(fixture::ID);
            self.retirement = true;
        }
        if self.retirement && self.app.desktop_sessions.idle_for_close() {
            self.seen.set(
                outcome
                    && count("exit") == 1
                    && count("bad-exit") == 0
                    && count("failure") == 0
                    && count("eof") >= 1,
            );
            if self.seen.get() {
                println!("Verified owned child focus, exact login-gate count, and graceful EOF/exit: {trace:?}.");
            } else {
                eprintln!("Disposable direct viewer retired with incomplete receipts: {trace:?}.");
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.since.elapsed() > Duration::from_secs(15)
            || count("failure") != 0
            || count("bad-exit") != 0
        {
            eprintln!(
                "Disposable direct viewer case {:?}, requests {}, receipts {trace:?}.",
                self.case, self.requests
            );
            self.app.desktop_sessions.close_host(fixture::ID);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(15));
    }
    fn persist_egui_memory(&self) -> bool {
        false
    }
}
