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
    retry: BackupRetry,
}

/// A failed file unlock never sleeps the UI. Measure from the end of the
/// attempt, not from the frame before password derivation started.
#[derive(Default)]
pub(super) struct BackupRetry {
    failures: u32,
    retry_at: Option<Instant>,
}

// Focus changes can arrive alongside queued input or a pointer release.
// Skip interactive controls for that frame, even on immediate refocus.
pub(super) fn backup_input_paused(ui: &mut Ui) -> bool {
    if ui.input(|i| !i.focused || i.events.contains(&egui::Event::WindowFocused(false))) {
        ui.label("Return to this window to continue.");
        if ui.input(|i| i.focused) {
            ui.ctx().request_repaint();
        }
        return true;
    }
    false
}

impl BackupRetry {
    pub(super) fn rejected(&mut self, now: Instant) {
        self.failures = (self.failures + 1).min(5);
        self.retry_at = Some(now + Duration::from_secs(1 << self.failures));
    }

    fn remaining(&self, now: Instant) -> Option<Duration> {
        self.retry_at?.checked_duration_since(now).filter(|left| !left.is_zero())
    }

    pub(super) fn waiting(&self, ui: &mut Ui, now: Instant) -> bool {
        let Some(delay) = self.remaining(now) else { return false };
        ui.ctx().request_repaint_after(delay);
        ui.label("Wait briefly before trying again.");
        true
    }
}

#[cfg(test)]
#[test]
fn backup_retry_doubles_and_caps_at_the_exact_boundary() {
    let mut retry = BackupRetry::default();
    let mut now = Instant::now();
    assert_eq!(retry.remaining(now), None);
    for seconds in [2, 4, 8, 16, 32, 32] {
        retry.rejected(now);
        let delay = Duration::from_secs(seconds);
        assert_eq!(retry.remaining(now), Some(delay));
        now += delay;
        let tick = Duration::from_nanos(1);
        assert_eq!(retry.remaining(now - tick), Some(tick));
        assert_eq!(retry.remaining(now), None);
    }
}

impl BackupPrompt {
    fn new(path: PathBuf, export: bool) -> Self {
        Self { path, export, password: SecretField::default(), confirmation: SecretField::default(), retry: BackupRetry::default() }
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
                "Export the last saved vault settings with a separate backup passphrase. Portable backups containing saved logins can be merged into an unprotected profile and then migrated."
            } else {
                "Encrypt a copy with a separate passphrase. Your active settings remain readable. You can merge backups with saved logins into an unprotected profile. Protected startup restore requires a backup without saved logins."
            };
            ui.label(RichText::new(help).size(11.0).color(palette.text_muted));
            if backup_input_paused(ui) {
                if let Some(prompt) = &mut self.backup_ui.prompt {
                    prompt.password.clear();
                    prompt.confirmation.clear();
                }
                return;
            }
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
                if !protected && ui.button("Review a backup").clicked() && self.legacy_backup_picker_allowed() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Server Launcher backup", &["slbackup", "json"]).pick_file()
                    {
                        self.backup_ui = BackupUiState { prompt: Some(BackupPrompt::new(path, false)), notice: None };
                    }
                }
            });

            if let Some(mut prompt) = self.backup_ui.prompt.take() {
                let passphrase = prompt.password.show(ui, "backup_passphrase", "Backup passphrase");
                let mut entered = passphrase.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if prompt.export {
                    let confirm = prompt.confirmation.show(ui, "confirm_backup_passphrase", "Confirm the passphrase");
                    entered |= confirm.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.label("Use at least 12 characters. You will need this passphrase to open the backup.");
                } else {
                    ui.label("Leave the passphrase blank for a legacy JSON file.");
                }
                let ready = !prompt.retry.waiting(ui, Instant::now()) && (!prompt.export ||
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
                        self.review_backup(&prompt.path, prompt.password.secret(), |preview| {
                            debug_assert!(preview.encrypted);
                            let description = format!(
                                "{} servers, {} SSH hosts, {} ADB devices, {} scripts, {} saved commands and {} autostart items.\n\nMatching records will be updated. Saved logins in the backup will be stored in the system credential store. This merge leaves Docker sudo preferences, package history, global Remote Desktop and log settings unchanged. Only merge trusted backups. Saved commands can run at startup.",
                                preview.servers, preview.ssh_hosts, preview.adb_devices, preview.scripts,
                                preview.saved_commands, preview.autostart_items,
                            );
                            rfd::MessageDialog::new()
                                .set_title("Merge encrypted backup?")
                                .set_description(description)
                                .set_buttons(rfd::MessageButtons::YesNo)
                                .show() == rfd::MessageDialogResult::Yes
                        })
                    };
                    prompt.password.clear();
                    prompt.confirmation.clear();
                    self.backup_ui.notice = Some(match result {
                        Ok(message) => {
                            let palette = self.palette();
                            ui.ctx().set_visuals(palette.egui_visuals());
                            self.last_applied_palette = Some(palette);
                            (message, false)
                        }
                        Err(error) => {
                            if !prompt.export {
                                prompt.retry.rejected(Instant::now());
                            }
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
