use std::{path::PathBuf, time::{Duration, Instant}};

mod secret_field { include!("secret_field.rs"); }
use secret_field::SecretField;

#[derive(Default)]
pub(crate) struct BackupUiState {
    prompt: Option<BackupPrompt>,
    notice: Option<(String, bool)>,
}

struct BackupPrompt {
    path: PathBuf,
    export: bool,
    password: SecretField,
    confirmation: SecretField,
    failures: u32,
    retry_at: Option<Instant>,
}

impl BackupPrompt {
    fn new(path: PathBuf, export: bool) -> Self {
        Self { path, export, password: SecretField::default(), confirmation: SecretField::default(), failures: 0, retry_at: None }
    }
}

impl LauncherApp {
    fn legacy_backup_picker_allowed(&mut self) -> bool {
        if let Err(error) = self.require_legacy_settings_access() {
            self.backup_ui.prompt = None;
            self.backup_ui.notice = Some((error, true));
            return false;
        }
        true
    }

    fn render_encrypted_backup(&mut self, ui: &mut Ui, palette: &crate::theme::ThemePalette, protected: bool) {
        settings_card(ui, palette, |ui| {
            ui.label(RichText::new("Encrypted backup").size(13.0).strong().color(palette.text_primary));
            let help = if protected {
                "Export the last saved vault settings with a separate backup passphrase. Unsaved edits are not included."
            } else {
                "Protect a copy with a separate passphrase. This does not encrypt your active configuration."
            };
            ui.label(RichText::new(help).size(11.0).color(palette.text_muted));
            ui.horizontal_wrapped(|ui| {
                if ui.button("Export encrypted backup").clicked() && (protected || self.legacy_backup_picker_allowed()) {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Server Launcher backup", &["slbackup"])
                        .set_file_name("server-launcher.slbackup").save_file()
                    {
                        let path = if path.extension().is_none() { path.with_extension("slbackup") } else { path };
                        self.backup_ui = BackupUiState { prompt: Some(BackupPrompt::new(path, true)), notice: None };
                    }
                }
                if !protected && ui.button("Preview a backup").clicked() && self.legacy_backup_picker_allowed() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Server Launcher backup", &["slbackup", "json"]).pick_file()
                    {
                        self.backup_ui = BackupUiState { prompt: Some(BackupPrompt::new(path, false)), notice: None };
                    }
                }
            });

            if let Some(mut prompt) = self.backup_ui.prompt.take() {
                if !ui.input(|i| i.focused) {
                    prompt.password.clear();
                    prompt.confirmation.clear();
                }
                let passphrase = prompt.password.show(ui, "backup_passphrase", "Backup passphrase");
                let mut entered = passphrase.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if prompt.export {
                    let confirm = prompt.confirmation.show(ui, "confirm_backup_passphrase", "Confirm the passphrase");
                    entered |= confirm.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.label("Use at least 12 characters. You will need this passphrase to open the backup.");
                } else {
                    ui.label("Leave the passphrase blank for a legacy JSON file.");
                }
                let delay = prompt.retry_at.and_then(|t| t.checked_duration_since(Instant::now()));
                if let Some(delay) = delay {
                    ui.ctx().request_repaint_after(delay);
                    ui.label("Wait briefly before trying again.");
                }
                let ready = delay.is_none() && (!prompt.export ||
                    (prompt.password.secret().chars().count() >= 12 &&
                    prompt.password.secret() == prompt.confirmation.secret()));
                let mut submit = false;
                let mut cancel = false;
                ui.horizontal(|ui| {
                    submit = ui.add_enabled(ready, egui::Button::new(if prompt.export { "Save backup" } else { "Inspect" })).clicked()
                        || (ready && entered);
                    cancel = ui.button("Cancel").clicked();
                });
                if !cancel && submit {
                    let result = if prompt.export {
                        self.export_encrypted_backup(&prompt.path, prompt.password.secret())
                            .map(|()| "Encrypted backup saved.".to_owned())
                    } else {
                        self.preview_backup(&prompt.path, prompt.password.secret()).map(|preview| format!(
                            "{}: {} servers, {} SSH hosts, {} ADB devices, {} scripts, {} saved commands, {} autostart items. Nothing was restored.",
                            if preview.encrypted { "Encrypted backup" } else { "Legacy JSON" },
                            preview.servers, preview.ssh_hosts, preview.adb_devices, preview.scripts,
                            preview.saved_commands, preview.autostart_items,
                        ))
                    };
                    prompt.password.clear();
                    prompt.confirmation.clear();
                    self.backup_ui.notice = Some(match result {
                        Ok(message) => (message, false),
                        Err(error) => {
                            prompt.failures = prompt.failures.saturating_add(1);
                            prompt.retry_at = (!prompt.export).then(|| Instant::now() + Duration::from_secs(1 << prompt.failures.min(5)));
                            self.backup_ui.prompt = Some(prompt);
                            (error, true)
                        }
                    });
                } else if cancel {
                    self.backup_ui.notice = None;
                } else {
                    self.backup_ui.prompt = Some(prompt);
                }
            }

            if let Some((notice, error)) = &self.backup_ui.notice {
                ui.label(RichText::new(notice).color(if *error { palette.warning } else { palette.text_secondary }));
            }
        });
    }
}
