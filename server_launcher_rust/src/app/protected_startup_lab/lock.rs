//! Synthetic Security/App Lock window; no real LauncherApp or new entrypoint.

#[path = "../../../../shared/storage/app_lock.rs"]
mod coordinator;
#[path = "../../../../shared/ui_kit/secret_field.rs"]
mod secret_field;

use super::{blocked, private_dir, publish_fixture, require, FACTOR, FIXTURE};
use coordinator::{AppLock, Phase};
use eframe::egui;
use launcher_core::vault::profile::{ConfigRoot, ConfigRootResolution};
use secret_field::SecretField;
use std::{
    cell::Cell,
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    process::Command,
    rc::Rc,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

pub(super) fn run() -> Result<(), Box<dyn std::error::Error>> {
    let home = tempfile::Builder::new()
        .prefix("server-launcher-lock-lab.")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")?;
    let config_home = home.path().join("config");
    let profile = config_home.join("server-launcher");
    let legacy = profile.join("servers.json");
    private_dir(&config_home)?;
    private_dir(&profile)?;
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&legacy)?
        .write_all(FIXTURE)?;
    publish_fixture(&config_home)?;
    let vault_file = profile.join(".launcher-vault/settings.slvault");
    let before = fs::read(&vault_file)?;
    let ConfigRootResolution::Resolved(root) =
        ConfigRoot::resolve(Some(config_home.as_os_str()), None)?
    else {
        return Err(io::Error::other("Cannot select synthetic app lock fixture.").into());
    };
    let mut lock = AppLock::new(root, FACTOR).map_err(blocked)?;
    let workers = lock
        .open_workers()
        .ok_or_else(|| io::Error::other("The synthetic vault is not available."))?;
    workers.start_shells()?;
    workers.start_transfer(|cancel, receipt| {
        let mut transfer = Command::new("/bin/sleep");
        transfer.arg("30").env_clear();
        let _ = crate::remote::ssh_file_transfer_output(
            None,
            transfer,
            Duration::from_secs(30),
            Some(cancel),
            receipt,
        );
    })?;

    let result = Rc::new(Cell::new((false, false)));
    let observed = result.clone();
    eframe::run_native(
        "Server Launcher synthetic Security",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default().with_inner_size([510.0, 270.0]),
            persist_window: false,
            persistence_path: Some(home.path().join("lab-window-state.ron")),
            ..Default::default()
        },
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(LockFrame {
                lock,
                factor: SecretField::default(),
                observed,
            }))
        }),
    )?;
    require(
        fs::read(&legacy)? == FIXTURE && fs::read(&vault_file)? == before,
        "Lock lab changed legacy or encrypted configuration.",
    )?;
    if result.get() == (true, true) {
        println!("App lock lab: certified all synthetic worker receipts and freshly authenticated after lock. Settings were unchanged.");
    } else {
        println!("App lock lab closed without verifying both lock and fresh unlock.");
    }
    Ok(())
}

struct LockFrame {
    lock: AppLock,
    factor: SecretField,
    observed: Rc<Cell<(bool, bool)>>,
}

impl eframe::App for LockFrame {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.lock.poll(Instant::now());
        let phase = self.lock.phase();
        let (was_locked, was_reopened) = self.observed.get();
        if matches!(phase, Phase::Locked { rejected: false }) {
            self.observed.set((true, was_reopened));
        } else if phase == Phase::Open && was_locked {
            self.observed.set((true, true));
        }
        if !ctx.input(|input| input.focused) {
            self.factor.clear();
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Security");
            ui.label("Disposable App Lock fixture. No real launcher, profiles or remote programs.");
            match phase {
                Phase::Open => {
                    ui.label("Synthetic vault unlocked.");
                    if ui.button("Lock now").clicked() {
                        self.lock.begin_lock(Instant::now());
                        ctx.request_repaint();
                    }
                }
                Phase::Waiting => {
                    ui.label("New work is blocked. Waiting for owned workers to finish.");
                }
                Phase::Blocked => {
                    ui.label(
                        "Lock not confirmed. Work and unlock remain unavailable. Close the lab.",
                    );
                }
                Phase::Locked { rejected } => {
                    ui.label("Locked. Enter the passphrase to authenticate again.");
                    ui.label(format!("Synthetic passphrase: {FACTOR}"));
                    self.factor.show(ui, "lab_lock_factor", "Vault passphrase");
                    if rejected {
                        ui.label("Could not unlock the protected fixture.");
                    }
                    if ui
                        .add_enabled(
                            !self.factor.secret().is_empty(),
                            egui::Button::new("Unlock"),
                        )
                        .clicked()
                    {
                        let factor = Zeroizing::new(self.factor.secret().to_owned());
                        self.factor.clear();
                        self.lock.unlock(factor);
                        ctx.request_repaint();
                    }
                }
                Phase::Unlocking => {
                    ui.label("Authenticating the protected fixture…");
                }
            }
        });
        if matches!(phase, Phase::Waiting | Phase::Unlocking) {
            ctx.request_repaint_after(Duration::from_millis(20));
        }
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }
}
