//! Data & Backup review takes sole ownership of the authenticated cold
//! destination. Never mount it on a running app or a legacy session.

use crate::app::storage_backup::{
    cold_startup::{ProtectedStartup, RestoreWriteFailure},
    protected_restore::{ProtectedRestoreReview, RestoreFormat, RestoreOperation},
};
use launcher_core::vault::profile::{AutomaticSnapshot, ProtectedRestoreSource};
use crate::app::settings::BackupRetry;
use std::{fs::File, time::Instant};

#[path = "../secret_field.rs"]
mod secret_field;
use self::secret_field::SecretField;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RestoreOutcome {
    Cancelled,
    Restored {
        operation: RestoreOperation,
        rollback_name: String,
    },
    Refused(String),
    Unconfirmed(String),
}

enum Step {
    Choose(Box<ProtectedStartup>),
    Review(ProtectedRestoreReview),
    Finished(RestoreOutcome),
}

enum SelectedBackup {
    Picker(Option<Vec<AutomaticSnapshot>>),
    File(File, RestoreFormat),
    Automatic(AutomaticSnapshot),
}

pub(crate) struct ColdRestorePanel {
    selected: SelectedBackup,
    step: Step,
    factor: SecretField,
    retry: BackupRetry,
    operation: Option<RestoreOperation>,
    notice: Option<String>,
    can_reselect: bool,
    trust_startup: bool,
}

impl ColdRestorePanel {
    pub(crate) fn select(destination: Box<ProtectedStartup>) -> Self {
        Self::with_selection(destination, SelectedBackup::Picker(None))
    }

    pub(crate) fn new(destination: Box<ProtectedStartup>, selected: File) -> Self {
        Self::from_file(destination, selected, RestoreFormat::Portable)
    }

    pub(crate) fn from_file(
        destination: Box<ProtectedStartup>,
        selected: File,
        format: RestoreFormat,
    ) -> Self {
        Self::with_selection(destination, SelectedBackup::File(selected, format))
    }

    pub(crate) fn new_automatic(
        destination: Box<ProtectedStartup>,
        selected: AutomaticSnapshot,
    ) -> Self {
        Self::with_selection(destination, SelectedBackup::Automatic(selected))
    }

    fn with_selection(destination: Box<ProtectedStartup>, selected: SelectedBackup) -> Self {
        Self {
            can_reselect: matches!(&selected, SelectedBackup::Picker(_)),
            trust_startup: false,
            selected,
            step: Step::Choose(destination),
            factor: SecretField::default(),
            retry: BackupRetry::default(),
            operation: None,
            notice: None,
        }
    }

    pub(crate) fn outcome(&self) -> Option<&RestoreOutcome> {
        match &self.step {
            Step::Finished(outcome) => Some(outcome),
            _ => None,
        }
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui) {
        self.show_with_clock(ui, Instant::now);
    }

    pub(super) fn show_with_clock(&mut self, ui: &mut egui::Ui, now: impl Fn() -> Instant) {
        if self.outcome().is_none()
            && ui.input(|input| {
                input.viewport().close_requested() || input.key_pressed(egui::Key::Escape)
            })
        {
            self.finish(RestoreOutcome::Cancelled);
        }
        ui.heading("Data & Backup");
        // A focus change can arrive in the same frame as queued text or a
        // pointer release. Do not let either reach a field or confirmation.
        if ui.input(|i| !i.focused || i.events.contains(&egui::Event::WindowFocused(false))) {
            self.factor.clear();
            self.trust_startup = false;
            ui.label("Return to this window to continue.");
            if ui.input(|i| i.focused) {
                ui.ctx().request_repaint();
            }
            return;
        }
        ui.label("Restore a supported encrypted backup while the launcher is not running.");

        match &self.step {
            Step::Choose(_) if matches!(self.selected, SelectedBackup::Picker(_)) => self.pick(ui),
            Step::Choose(_) => {
                ui.label("Choose what to restore");
                ui.radio_value(
                    &mut self.operation,
                    Some(RestoreOperation::MergeServers),
                    "Merge new servers",
                );
                ui.radio_value(
                    &mut self.operation,
                    Some(RestoreOperation::Replace),
                    "Replace all settings",
                );
                let source_ready = match &self.selected {
                    SelectedBackup::Picker(_) => return,
                    SelectedBackup::File(_, format) => {
                        if *format == RestoreFormat::MigrationArchive {
                            ui.label("Encrypted migration archive. Enter the password used when protection was enabled.");
                        }
                        self.factor
                            .show(ui, "cold_restore_factor", "Backup passphrase");
                        !self.retry.waiting(ui, now()) && !self.factor.secret().is_empty()
                    }
                    SelectedBackup::Automatic(_) => {
                        ui.label("Selected automatic backup from this protected profile.");
                        true
                    }
                };
                if let Some(notice) = self.notice.as_ref() {
                    ui.label(notice);
                }
                let ready = self.operation.is_some() && source_ready;
                let (review, cancel) = ui
                    .horizontal_wrapped(|ui| {
                        (
                            ui.add_enabled(ready, egui::Button::new("Review backup"))
                                .clicked(),
                            ui.button("Cancel restore").clicked(),
                        )
                    })
                    .inner;
                if cancel {
                    self.finish(RestoreOutcome::Cancelled);
                } else if review {
                    self.stage(now);
                } else if self.can_reselect && ui.button("Choose another backup").clicked() {
                    self.selected = SelectedBackup::Picker(None);
                    self.factor.clear();
                    self.operation = None;
                    self.notice = None;
                }
            }
            Step::Review(review) => {
                let preview = review.preview();
                if preview.format == RestoreFormat::MigrationArchive {
                    ui.label("Source: original settings from before vault protection.");
                }
                let (label, help) = match preview.operation {
                    RestoreOperation::MergeServers => {
                        let incoming = &preview.incoming;
                        let added = preview.result.servers - preview.current.servers;
                        let skipped = incoming.servers - added;
                        let others = incoming.ssh_hosts
                            + incoming.adb_devices
                            + incoming.scripts
                            + incoming.saved_commands
                            + incoming.downloads;
                        ui.label(format!(
                            "Servers to add: {added}. Matching keys skipped: {skipped}. Other records skipped: {others}."
                        ));
                        (
                            "Confirm merge",
                            "Keep existing servers and all app settings. Add only new servers.",
                        )
                    }
                    RestoreOperation::Replace => (
                        "Confirm replacement",
                        "Replace all settings with the backup, not just its servers.",
                    ),
                };
                ui.label(help);
                for (label, counts) in [
                    ("Current", &preview.current),
                    ("Backup", &preview.incoming),
                    ("After restore", &preview.result),
                ] {
                    ui.label(format!(
                        "{label}: {} servers, {} SSH hosts, {} ADB devices, {} scripts, {} commands, {} downloads, {} autostart items.",
                        counts.servers, counts.ssh_hosts, counts.adb_devices, counts.scripts,
                        counts.saved_commands, counts.downloads, counts.autostart_items
                    ));
                }
                let starts = preview.result.autostart_items > 0;
                if starts {
                    ui.checkbox(
                        &mut self.trust_startup,
                        "I trust these commands to run after unlock",
                    );
                }
                ui.label("An encrypted rollback copy will be verified before any change.");
                // Focus from the previous step must not carry into confirmation.
                let (confirm, back) = ui
                    .push_id("cold_restore_confirm_step", |ui| {
                        ui.horizontal_wrapped(|ui| {
                            (
                                ui.add_enabled(
                                    !starts || self.trust_startup,
                                    egui::Button::new(label),
                                )
                                .clicked(),
                                ui.button("Back to review options").clicked(),
                            )
                        })
                        .inner
                    })
                    .inner;
                if back {
                    if let Step::Review(review) = self.take_step() {
                        self.step = Step::Choose(review.cancel());
                    }
                } else if confirm {
                    self.confirm();
                }
            }
            Step::Finished(outcome) => {
                let notice = match outcome {
                    RestoreOutcome::Cancelled => "Restore cancelled. Nothing was changed.".to_owned(),
                    RestoreOutcome::Restored { rollback_name, .. } => format!(
                        "Restore verified. Encrypted rollback: {rollback_name}. Reopen and unlock before using the new settings."
                    ),
                    RestoreOutcome::Refused(error) => format!("Restore not applied. {error}"),
                    RestoreOutcome::Unconfirmed(rollback_name) => format!(
                        "Restore could not be confirmed. Encrypted rollback: {rollback_name}. Exit before checking the vault again."
                    ),
                };
                ui.label(notice);
                if ui.button("Close restore").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn pick(&mut self, ui: &mut egui::Ui) {
        let (Step::Choose(destination), SelectedBackup::Picker(choices)) =
            (&self.step, &mut self.selected)
        else {
            return;
        };
        ui.label("Choose a private file (mode 0600) or a verified automatic copy. Backups containing saved login credentials are not supported.");
        for (label, extensions, format) in [
            (
                "Open encrypted file",
                &["slbackup", "slvault"][..],
                RestoreFormat::Portable,
            ),
            (
                "Open migration archive",
                &["slarchive"][..],
                RestoreFormat::MigrationArchive,
            ),
        ] {
            if ui.button(label).clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter(label, extensions)
                    .pick_file()
                {
                    match ProtectedRestoreSource::open_selected(&path) {
                        Ok(file) => {
                            self.selected = SelectedBackup::File(file, format);
                            self.notice = None;
                            return;
                        }
                        Err(error) => self.notice = Some(error),
                    }
                }
            }
        }
        let refresh = if choices.is_none() {
            "Show automatic backups"
        } else {
            "Refresh automatic backups"
        };
        if ui.button(refresh).clicked() {
            self.notice = None;
            *choices = match destination.automatic_snapshots() {
                Ok(list) => Some(list),
                Err(error) => {
                    self.notice = Some(error);
                    None
                }
            };
        }
        if let Some(notice) = &self.notice {
            ui.label(notice);
        }
        if ui.button("Cancel restore").clicked() {
            self.finish(RestoreOutcome::Cancelled);
            return;
        }
        if let Some(list) = choices {
            if list.is_empty() {
                ui.label("No automatic backups yet.");
            }
            for (index, copy) in list.iter().enumerate() {
                let modified: chrono::DateTime<chrono::Local> = copy.modified().into();
                let select = ui
                    .horizontal_wrapped(|ui| {
                        let clicked = ui.button(format!("Backup {}", index + 1)).clicked();
                        ui.label(modified.format("%Y-%m-%d %H:%M:%S %Z").to_string());
                        clicked
                    })
                    .inner;
                if select {
                    self.selected = SelectedBackup::Automatic(list.remove(index));
                    self.notice = None;
                    break;
                }
            }
        }
    }

    fn stage(&mut self, now: impl FnOnce() -> Instant) {
        self.trust_startup = false;
        let Some(operation) = self.operation else {
            return;
        };
        if let Step::Choose(destination) = self.take_step() {
            let result = match &self.selected {
                SelectedBackup::Picker(_) => return,
                SelectedBackup::File(selected, format) => {
                    let Ok(selected) = selected.try_clone() else {
                        self.finish(RestoreOutcome::Refused(
                            "Cannot read the selected backup.".into(),
                        ));
                        return;
                    };
                    let result = ProtectedRestoreReview::stage_recoverable(
                        destination,
                        selected,
                        self.factor.secret(),
                        operation,
                        *format,
                    );
                    // Keep the delay across re-selection, including a change
                    // from portable to migration archive, until file review succeeds.
                    if result.is_err() {
                        self.retry.rejected(now());
                    } else {
                        self.retry = BackupRetry::default();
                    }
                    result
                }
                SelectedBackup::Automatic(selected) => {
                    ProtectedRestoreReview::stage_automatic_recoverable(
                        destination,
                        selected,
                        operation,
                    )
                }
            };
            self.factor.clear();
            self.notice = None;
            self.step = match result {
                Ok(review) => Step::Review(review),
                Err((destination, error)) => {
                    self.notice = Some(error);
                    Step::Choose(destination)
                }
            };
        }
    }

    fn confirm(&mut self) {
        if let Step::Review(review) = self.take_step() {
            let operation = review.preview().operation;
            let mut id = [0u8; 16];
            let outcome = if getrandom::fill(&mut id).is_err() {
                RestoreOutcome::Refused("Secure randomness unavailable.".into())
            } else {
                match review.confirm(operation, id) {
                    Ok((destination, rollback)) => {
                        drop(destination);
                        RestoreOutcome::Restored {
                            operation,
                            rollback_name: rollback.file_name().to_string_lossy().into_owned(),
                        }
                    }
                    Err(RestoreWriteFailure::Refused(error)) => RestoreOutcome::Refused(error),
                    Err(RestoreWriteFailure::Unconfirmed { rollback_name }) => {
                        RestoreOutcome::Unconfirmed(rollback_name)
                    }
                }
            };
            self.finish(outcome);
        }
    }

    fn take_step(&mut self) -> Step {
        std::mem::replace(&mut self.step, Step::Finished(RestoreOutcome::Cancelled))
    }

    fn finish(&mut self, outcome: RestoreOutcome) {
        self.factor.clear();
        self.notice = None;
        self.step = Step::Finished(outcome);
    }
}
