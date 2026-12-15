//! Data & Backup cold-only review. Mounted by the disposable Linux lab,
//! never by an already-running LauncherApp or the ordinary legacy picker.

use crate::app::storage_backup::{
    cold_startup::{ProtectedStartup, RestoreWriteFailure},
    protected_restore::{ProtectedRestoreReview, RestoreOperation},
};
use std::{ffi::OsString, fs::File};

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
    Portable(File),
    Automatic(OsString),
}

pub(crate) struct ColdRestorePanel {
    selected: SelectedBackup,
    step: Step,
    factor: SecretField,
    operation: Option<RestoreOperation>,
    notice: Option<String>,
}

impl ColdRestorePanel {
    pub(crate) fn new(destination: Box<ProtectedStartup>, selected: File) -> Self {
        Self::with_selection(destination, SelectedBackup::Portable(selected))
    }

    pub(crate) fn new_automatic(destination: Box<ProtectedStartup>, selected: OsString) -> Self {
        Self::with_selection(destination, SelectedBackup::Automatic(selected))
    }

    fn with_selection(destination: Box<ProtectedStartup>, selected: SelectedBackup) -> Self {
        Self {
            selected,
            step: Step::Choose(destination),
            factor: SecretField::default(),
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
        if !ui.input(|input| input.focused) {
            self.factor.clear();
        }
        if self.outcome().is_none()
            && ui.input(|input| {
                input.viewport().close_requested() || input.key_pressed(egui::Key::Escape)
            })
        {
            self.finish(RestoreOutcome::Cancelled);
        }
        ui.heading("Data & Backup");
        ui.label("Restore a supported encrypted backup while the launcher is not running.");

        match &self.step {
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
                    SelectedBackup::Portable(_) => {
                        self.factor.show(ui, "cold_restore_factor", "Backup passphrase");
                        !self.factor.secret().is_empty()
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
                    self.stage();
                }
            }
            Step::Review(review) => {
                let preview = review.preview();
                let (label, help) = match preview.operation {
                    RestoreOperation::MergeServers => (
                        "Confirm merge",
                        "Add new servers. Existing servers and all other settings stay unchanged.",
                    ),
                    RestoreOperation::Replace => (
                        "Confirm replacement",
                        "Replace all settings with the backup, not just its servers.",
                    ),
                };
                ui.label(help);
                ui.label(format!(
                    "Servers: {} current, {} in backup, {} after restore.",
                    preview.servers_before, preview.servers_in_source, preview.servers_after,
                ));
                ui.label("An encrypted rollback copy will be verified before any change.");
                // Focus from the previous step must not carry into confirmation.
                let (confirm, back) = ui
                    .push_id("cold_restore_confirm_step", |ui| {
                        ui.horizontal_wrapped(|ui| {
                            (
                                ui.button(label).clicked(),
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

    fn stage(&mut self) {
        let Some(operation) = self.operation else {
            return;
        };
        if let Step::Choose(destination) = self.take_step() {
            let result = match &self.selected {
                SelectedBackup::Portable(selected) => {
                    let Ok(selected) = selected.try_clone() else {
                        self.finish(RestoreOutcome::Refused(
                            "Cannot read the selected backup.".into(),
                        ));
                        return;
                    };
                    ProtectedRestoreReview::stage_recoverable(
                        destination,
                        selected,
                        self.factor.secret(),
                        operation,
                    )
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
