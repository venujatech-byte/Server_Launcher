//! A separate, disposable cold restore fixture; no LauncherApp is created.

use crate::app::protected_restore as panel;

use super::{
    admit, blocked, prepare_credential_free_settings, private_dir, publish_fixture, require,
    FACTOR, FIXTURE,
};
use crate::app::storage_backup::protected_restore::RestoreOperation;
use eframe::egui;
use launcher_core::vault::{profile::ProtectedSnapshotOutcome, Vault};
use panel::{ColdRestorePanel, RestoreOutcome};
use std::{
    cell::RefCell,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    rc::Rc,
};

const SOURCE_FACTOR: &str = "synthetic backup only";
const ARCHIVE: &[u8] =
    br#"{"servers":[{"key":"restored","name":"Restored fixture","command":"unused"}],"ssh_hosts":[]}"#;

pub(super) fn run(automatic: bool) -> Result<(), Box<dyn std::error::Error>> {
    let home = tempfile::Builder::new()
        .prefix("server-launcher-restore-lab.")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")?;
    let config_home = home.path().join("config");
    let profile = config_home.join("server-launcher");
    private_dir(&config_home)?;
    private_dir(&profile)?;
    let legacy = profile.join("servers.json");
    let initial = if automatic { ARCHIVE } else { FIXTURE };
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&legacy)?
        .write_all(initial)?;
    publish_fixture(&config_home)?;

    let vault = profile.join(".launcher-vault");
    let encrypted = vault.join("settings.slvault");
    let marker = vault.join("active.v1");
    let marker_identity = fs::metadata(&marker)?.ino();
    let old_payload = prepare_credential_free_settings(FIXTURE).map_err(io::Error::other)?;
    let destination = admit(&config_home, FACTOR).map_err(blocked)?;
    let (panel, archive) = if automatic {
        let mut destination = destination;
        let original = serde_json::from_slice(FIXTURE)?;
        destination
            .save(&original)
            .map_err(|_| io::Error::other("Cannot write synthetic restored destination."))?;
        require(
            destination.last_snapshot_outcome() == ProtectedSnapshotOutcome::Written,
            "Synthetic automatic backup was not acknowledged.",
        )?;
        // This disposable history was empty before the preceding save.
        let mut entries = fs::read_dir(vault.join("automatic-backups"))?;
        let archived = entries.next().transpose()?
            .ok_or_else(|| io::Error::other("Synthetic automatic backup is missing."))?;
        require(entries.next().is_none(), "Expected one synthetic automatic backup.")?;
        let selected = destination.automatic_snapshots().map_err(io::Error::other)?
            .pop().ok_or_else(|| io::Error::other("No authenticated automatic backup."))?;
        (ColdRestorePanel::new_automatic(destination, selected), archived.path())
    } else {
        let archive = home.path().join("fixed-synthetic-backup.slbackup");
        let payload = prepare_credential_free_settings(ARCHIVE).map_err(io::Error::other)?;
        Vault::create(&archive, SOURCE_FACTOR, &payload).map_err(io::Error::other)?;
        (ColdRestorePanel::new(destination, File::open(&archive)?), archive)
    };
    let before = fs::read(&encrypted)?;
    let source = fs::read(&archive)?;
    let outcome = Rc::new(RefCell::new(None));
    let report = outcome.clone();
    eframe::run_native(
        "Server Launcher synthetic cold restore",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default().with_inner_size([520.0, 340.0]),
            persist_window: false,
            persistence_path: Some(home.path().join("lab-window-state.ron")),
            ..Default::default()
        },
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(ColdRestoreFrame { panel, report, automatic }))
        }),
    )?;

    // The cold view dropped all old settings and both vault leases. Require
    // a fresh authenticated admission after window exit (never old memory).
    require(
        fs::read(&legacy)? == initial
            && fs::read(&archive)? == source
            && fs::metadata(&marker)?.ino() == marker_identity,
        "Restore lab changed input, legacy settings or marker.",
    )?;
    match outcome.take() {
        Some(RestoreOutcome::Restored {
            operation,
            rollback_name,
        }) => {
            let fresh = admit(&config_home, FACTOR).map_err(blocked)?;
            let cfg = fresh
                .config()
                .ok_or_else(|| io::Error::other("Restored vault is not open."))?;
            let rollback_path = vault.join(rollback_name);
            let rollback = Vault::open(&rollback_path)
                .and_then(|file| file.unlock(FACTOR))
                .and_then(|unlocked| unlocked.read())
                .map_err(io::Error::other)?;
            let settings_match = match operation {
                RestoreOperation::MergeServers => {
                    cfg.theme.as_deref() == Some("dark") && cfg.journal_refresh_interval == Some(17)
                }
                RestoreOperation::Replace => {
                    cfg.theme.is_none() && cfg.journal_refresh_interval.is_none()
                }
            };
            require(
                cfg.servers.len() == 1 && cfg.servers[0].key == "restored"
                    && settings_match && fs::read(rollback_path)? == before
                    && rollback == old_payload && !vault.join(".settings-save-pending").exists(),
                "Fresh admission, original rollback or the selected restore operation did not match.",
            )?;
            println!("Cold restore lab: reviewed {operation:?}, verified encrypted rollback and freshly reopened the result. No launcher services started.");
        }
        None | Some(RestoreOutcome::Cancelled | RestoreOutcome::Refused(_)) => {
            require(
                fs::read(&encrypted)? == before,
                "Unconfirmed input changed active settings.",
            )?;
            println!("Cold restore lab: no restore was committed.");
        }
        Some(RestoreOutcome::Unconfirmed(_)) => {
            return Err(io::Error::other("Cold restore lab could not confirm publication.").into());
        }
    }
    Ok(())
}

struct ColdRestoreFrame {
    panel: ColdRestorePanel,
    report: Rc<RefCell<Option<RestoreOutcome>>>,
    automatic: bool,
}

impl eframe::App for ColdRestoreFrame {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.label("Disposable fixture only. No real settings or file picker.");
            if !self.automatic {
                ui.label(format!("Synthetic backup passphrase: {SOURCE_FACTOR}"));
            }
            egui::ScrollArea::vertical().show(ui, |ui| self.panel.show(ui));
        });
        self.report.replace(self.panel.outcome().cloned());
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }
}
