//! Only authenticated, saved and idle Linux profiles can change factors.
//! Credentials are masked even in text-edit history, and the KDF owns the
//! sole storage session until the desktop joins its worker.
use super::{AppSettingsStorage, LauncherApp, SettingsTab};
use crate::app::{vault_input::SecretField, ProtectedStartup};
use eframe::egui::{self, Context, Ui, ViewportCommand};
use launcher_core::vault::{
    ConvenienceMode, KeyChangeError, RecoveryConfirmation, RecoveryProposal,
};
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(in crate::app) struct NewPassword {
    first: SecretField,
    repeat: SecretField,
}

impl NewPassword {
    pub(in crate::app) fn show(&mut self, ui: &mut Ui) {
        self.first
            .show(ui, "new", "New password (at least 12 characters)");
        self.repeat.show(ui, "repeat", "Repeat new password");
        if !self.repeat.secret().is_empty() && self.value().is_none() {
            ui.label("Enter the same password twice, with at least 12 characters.");
        }
    }

    pub(in crate::app) fn value(&self) -> Option<&str> {
        let password = self.first.secret();
        (password.trim().chars().count() >= 12 && password == self.repeat.secret())
            .then_some(password)
    }
}

pub(super) enum Form {
    Password(SecretField, NewPassword),
    Reveal(RecoveryProposal),
    Confirm(RecoveryConfirmation, SecretField, SecretField),
    Startup {
        mode: ConvenienceMode,
        current: SecretField,
        pin: SecretField,
        repeat: SecretField,
    },
}

#[derive(Default)]
pub(super) enum Edit {
    #[default]
    Idle,
    Form(Box<Form>),
    Saving(thread::JoinHandle<(Box<ProtectedStartup>, Result<(), KeyChangeError>)>),
    Retired,
}

enum Action {
    Wait,
    Hide,
    Save,
    Cancel,
}

fn mode_label(mode: ConvenienceMode) -> &'static str {
    match mode {
        ConvenienceMode::Password => "Password",
        ConvenienceMode::Pin => "4-digit PIN",
        ConvenienceMode::Automatic => "Open automatically",
    }
}

impl Form {
    fn show(&mut self, ui: &mut Ui) -> Action {
        let (title, ready) = match self {
            Self::Password(current, new) => {
                ui.heading("Change vault password");
                current.show(ui, "current", "Current password");
                new.show(ui);
                (
                    "Change password",
                    !current.secret().is_empty()
                        && new.value().is_some_and(|v| v != current.secret()),
                )
            }
            Self::Startup {
                mode,
                current,
                pin,
                repeat,
            } => {
                ui.heading("Startup sign-in");
                ui.label("Choose how to open your encrypted settings on this device. Your master password is still needed to change credentials or startup sign-in.");
                ui.horizontal_wrapped(|ui| {
                    for option in [
                        ConvenienceMode::Password,
                        ConvenienceMode::Pin,
                        ConvenienceMode::Automatic,
                    ] {
                        if ui
                            .selectable_label(*mode == option, mode_label(option))
                            .clicked()
                        {
                            *mode = option;
                            pin.clear();
                            repeat.clear();
                        }
                    }
                });
                match mode {
                    ConvenienceMode::Password => {
                        ui.label("Require the master password at each startup.");
                    }
                    ConvenienceMode::Pin => {
                        ui.label("A four-digit PIN uses this device's stored credential and offers less protection than the master password.");
                    }
                    ConvenienceMode::Automatic => {
                        ui.label("Anyone who can access this unlocked Linux account may open your encrypted settings without your master password.");
                    }
                }
                ui.label("Password viewing PIN (optional for startup with master password or automatic sign-in).");
                pin.show_pin(ui, "startup_pin", "New four-digit PIN");
                repeat.show_pin(ui, "startup_pin_repeat", "Repeat PIN");
                current.show(ui, "current", "Current master password");
                (
                    "Save sign-in preference",
                    !current.secret().is_empty()
                        && ((*mode != ConvenienceMode::Pin && pin.secret().is_empty() && repeat.secret().is_empty())
                            || (pin.valid_pin() && pin.secret() == repeat.secret())),
                )
            }
            Self::Reveal(proposal) => {
                let Some(key) = proposal.visible_key() else {
                    return Action::Cancel;
                };
                ui.heading("Save your recovery key");
                ui.label("Write down all 43 characters in order, without spaces. Anyone with the key can reset your password. Changing windows cancels this setup.");
                // Never give a full key to egui text, selection, accessibility or clipboard.
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 72.0),
                    egui::Sense::hover(),
                );
                for (at, ch) in key.chars().enumerate() {
                    let pos =
                        rect.min + egui::vec2((at % 15) as f32 * 13.0, (at / 15) as f32 * 24.0);
                    ui.painter().text(
                        pos,
                        egui::Align2::LEFT_TOP,
                        ch,
                        egui::FontId::monospace(18.0),
                        ui.visuals().strong_text_color(),
                    );
                }
                ui.label("This is shown once. Nothing changes until you re-enter it with your current password within five minutes.");
                ("I saved the key", true)
            }
            Self::Confirm(pending, key, current) => {
                if pending.expired() {
                    return Action::Cancel;
                }
                ui.heading("Confirm recovery key");
                ui.label("The new key will replace any previous recovery key for this vault.");
                key.show(ui, "reentered", "All 43 characters of the new key");
                current.show(ui, "current", "Current password");
                (
                    "Save recovery key",
                    key.secret().len() == 43 && !current.secret().is_empty(),
                )
            }
        };
        if !matches!(self, Self::Password(..)) {
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
        ui.label("Older backups still require their original credentials.");
        ui.horizontal_wrapped(|ui| {
            if ui.button("Cancel").clicked() {
                Action::Cancel
            } else if ui.add_enabled(ready, egui::Button::new(title)).clicked() {
                if matches!(self, Self::Reveal(_)) {
                    Action::Hide
                } else {
                    Action::Save
                }
            } else {
                Action::Wait
            }
        })
        .inner
    }

    fn commit(self, profile: &mut ProtectedStartup, home: &Path) -> Result<(), KeyChangeError> {
        match self {
            Self::Password(current, new) => profile.change_password(
                home,
                current.secret(),
                new.value().ok_or(KeyChangeError::Rejected)?,
            ),
            Self::Confirm(pending, key, current) => {
                profile.confirm_recovery_key(home, pending, key.secret(), current.secret())
            }
            Self::Startup {
                mode,
                current,
                pin,
                repeat,
            } => {
                let pin = if mode == ConvenienceMode::Pin || !pin.secret().is_empty() || !repeat.secret().is_empty() {
                    if !pin.valid_pin() || pin.secret() != repeat.secret() {
                        return Err(KeyChangeError::Rejected);
                    }
                    Some(pin.secret())
                } else {
                    None
                };
                profile.set_convenience(home, current.secret(), mode, pin)
            }
            Self::Reveal(_) => Err(KeyChangeError::Rejected),
        }
    }
}

impl LauncherApp {
    pub(super) fn factor_controls(&mut self, ui: &mut Ui) {
        let AppSettingsStorage::Protected(profile) = &self.settings_storage else {
            return;
        };
        let palette = self.palette();
        use crate::remote_desktop::ui_kit as kit;
        ui.add_space(6.0);
        let title = if profile.has_recovery_key() {
            "Replace recovery key"
        } else {
            "Set up recovery key"
        };
        let mode = profile.convenience_mode();
        ui.label(egui::RichText::new("Startup sign-in").size(14.0).strong().color(palette.text_primary));
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Sign-in method").size(12.0).color(palette.text_secondary));
            egui::Frame::none().fill(palette.accent_subtle).rounding(99.0).inner_margin(egui::Margin::symmetric(10.0, 4.0)).show(ui, |ui| {
                ui.label(egui::RichText::new(mode_label(mode)).size(11.5).color(palette.accent));
            });
        });
        ui.label(egui::RichText::new(if profile.has_pin() { "Password viewing PIN is configured." } else { "Set a PIN to view saved connection passwords." }).size(11.0).color(palette.text_muted));
        if self.cold_close.retry.waiting(ui, Instant::now()) {
            return;
        }
        let mut require_sign_in = mode != ConvenienceMode::Automatic;
        let toggle = kit::switch(ui, &mut require_sign_in, "Require sign-in at startup", None, &palette).changed();
        let (startup, password, recovery) = ui
            .horizontal_wrapped(|ui| {
                (
                    kit::secondary_button(ui, "Change startup sign-in", &palette).clicked(),
                    kit::secondary_button(ui, "Change password", &palette).clicked(),
                    kit::secondary_button(ui, title, &palette).clicked(),
                )
            })
            .inner;
        if !toggle && !startup && !password && !recovery {
            return;
        }
        let form = self.idle_profile(ui.ctx()).and_then(|(home, profile)| {
            if toggle || startup {
                Ok(Form::Startup {
                    mode: if toggle {
                        if require_sign_in { ConvenienceMode::Password } else { ConvenienceMode::Automatic }
                    } else { mode },
                    current: Default::default(),
                    pin: Default::default(),
                    repeat: Default::default(),
                })
            } else if recovery {
                profile
                    .propose_recovery_key(home)
                    .map(Form::Reveal)
                    .map_err(|_| "Could not prepare a recovery key. Nothing changed.")
            } else {
                Ok(Form::Password(Default::default(), Default::default()))
            }
        });
        self.cold_close.confirm_until = None;
        self.cold_close.notice = match form {
            Ok(form) => {
                self.cold_close.edit = Edit::Form(Box::new(form));
                ui.ctx().request_repaint();
                None
            }
            Err(reason) => Some(reason),
        };
    }

    fn save_factor(&mut self, ctx: &Context, form: Box<Form>) -> Edit {
        let home = match self.idle_profile(ctx) {
            Ok((home, _)) => home.to_owned(),
            Err(reason) => {
                self.cold_close.notice = Some(reason);
                return Edit::Idle;
            }
        };
        let AppSettingsStorage::Protected(profile) = &mut self.settings_storage else {
            return Edit::Retired;
        };
        let Some(mut owned) = profile.take_for_key_change() else {
            return Edit::Retired;
        };
        thread::Builder::new()
            .name("Vault credentials".into())
            .spawn(move || {
                let result = form.commit(&mut owned, &home);
                (owned, result)
            })
            .map_or(Edit::Retired, Edit::Saving)
    }

    pub(super) fn factor_frame(&mut self, ctx: &Context) -> bool {
        if matches!(self.cold_close.edit, Edit::Idle) {
            return false;
        }
        let edit = std::mem::take(&mut self.cold_close.edit);
        let close = ctx.input(|i| i.viewport().close_requested());
        self.cold_close.edit = match edit {
            Edit::Idle => unreachable!(),
            Edit::Form(mut form) => {
                let cancel = close
                    || !self.settings_modal_open
                    || self.settings_active_tab != SettingsTab::Security
                    || ctx.input(|i| {
                        !i.focused
                            || i.key_pressed(egui::Key::Escape)
                            || i.events.contains(&egui::Event::WindowFocused(false))
                    });
                let action = if cancel {
                    Action::Cancel
                } else {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| {
                            egui::ScrollArea::vertical()
                                .show(ui, |ui| {
                                    ui.vertical_centered(|ui| {
                                        ui.set_max_width(ui.available_width().min(420.0));
                                        form.show(ui)
                                    })
                                    .inner
                                })
                                .inner
                        })
                        .inner
                };
                match action {
                    Action::Wait => {
                        self.cold_close.edit = Edit::Form(form);
                        return true;
                    }
                    Action::Cancel => Edit::Idle,
                    Action::Hide => match *form {
                        Form::Reveal(proposal) => Edit::Form(Box::new(Form::Confirm(
                            proposal.hide(),
                            Default::default(),
                            Default::default(),
                        ))),
                        _ => Edit::Idle,
                    },
                    Action::Save => self.save_factor(ctx, form),
                }
            }
            Edit::Saving(worker) => {
                if close {
                    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                }
                if worker.is_finished() {
                    match worker.join() {
                        Ok((owned, result))
                            if owned.config().is_some()
                                && result != Err(KeyChangeError::ReopenRequired) =>
                        {
                            self.settings_storage = AppSettingsStorage::Protected(owned);
                            self.cold_close.notice = Some(if result.is_ok() {
                                self.cold_close.retry = Default::default();
                                "Vault credentials updated. Older backups still require their original credentials."
                            } else {
                                self.cold_close.retry.rejected(Instant::now());
                                "Could not verify these credentials. Nothing changed."
                            });
                            Edit::Idle
                        }
                        _ => Edit::Retired,
                    }
                } else {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.label("Verifying and updating vault credentials…");
                        ui.spinner();
                    });
                    ctx.request_repaint_after(Duration::from_millis(75));
                    self.cold_close.edit = Edit::Saving(worker);
                    return true;
                }
            }
            Edit::Retired => {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.label("The vault update could not be verified. Close and reopen Server Launcher to authenticate again.");
                    if ui.button("Close").clicked() { ctx.send_viewport_cmd(ViewportCommand::Close); }
                });
                self.cold_close.edit = Edit::Retired;
                return true;
            }
        };
        ctx.request_repaint();
        true
    }
}
