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
    Disable { has_pin: bool, use_pin: bool, current: SecretField },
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
    fn dialog(&mut self, ctx: &Context, p: &crate::theme::ThemePalette) -> Action {
        let screen = ctx.screen_rect();
        let width = (screen.width() - 56.0).clamp(200.0, 400.0);
        egui::CentralPanel::default().frame(egui::Frame::none().fill(p.bg_app)).show(ctx, |_| {});
        egui::Window::new("Vault verification")
            .id(egui::Id::new("vault-factor-dialog"))
            .title_bar(false).resizable(false).movable(false).fade_in(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_size(egui::vec2(width, 0.0)).min_width(width).max_width(width)
            .frame(egui::Frame::none().fill(p.bg_card).rounding(16.0).inner_margin(18.0))
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.set_max_height((screen.height() - 64.0).max(100.0));
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 9.0);
                egui::ScrollArea::vertical()
                    .show(ui, |ui| self.show(ui, p)).inner
            }).and_then(|window| window.inner).unwrap_or(Action::Wait)
    }

    fn show(&mut self, ui: &mut Ui, p: &crate::theme::ThemePalette) -> Action {
        let (icon, heading) = match self {
            Self::Disable { .. } => (crate::lucide::SHIELD, "Turn off startup sign-in?"),
            Self::Startup { .. } => (crate::lucide::SHIELD, "Startup sign-in"),
            Self::Password(..) => (crate::lucide::LOCK, "Change vault password"),
            Self::Reveal(_) => (crate::lucide::KEY, "Save your recovery key"),
            Self::Confirm(..) => (crate::lucide::KEY, "Confirm recovery key"),
        };
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(icon).size(16.0).color(p.accent));
            ui.label(egui::RichText::new(heading).strong().size(16.0).color(p.text_primary));
        });
        let help = |ui: &mut Ui, text: &str| {
            ui.label(egui::RichText::new(text).size(12.0).color(p.text_secondary));
        };
        let (title, ready) = match self {
            Self::Disable { has_pin, use_pin, current } => {
                help(ui, "Anyone using this unlocked Linux account will be able to open your encrypted settings. Your vault remains encrypted.");
                if *has_pin {
                    ui.horizontal(|ui| {
                        let previous = *use_pin;
                        ui.selectable_value(use_pin, true, "4-digit PIN");
                        ui.selectable_value(use_pin, false, "Master password");
                        if previous != *use_pin { current.clear(); }
                    });
                }
                let valid = if *use_pin {
                    current.show_pin(ui, "verify_pin", "Enter your current PIN");
                    current.valid_pin()
                } else {
                    current.show(ui, "verify_password", "Current master password");
                    !current.secret().is_empty()
                };
                ("Turn off sign-in", valid)
            }
            Self::Password(current, new) => {
                help(ui, "Enter your current password and choose a new one for this vault.");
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
                help(ui, "Choose how to open this vault on this device.");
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
                help(ui, if *mode == ConvenienceMode::Pin {
                    "Set a PIN for startup and viewing saved passwords."
                } else {
                    "Leave both PIN fields blank to keep your current password viewing settings."
                });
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
                help(ui, "Write down all 43 characters in order, without spaces. The key appears only once. Switching windows cancels setup.");
                // Never give a full key to egui text, selection, accessibility or clipboard.
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 86.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(rect, 10.0, p.bg_input);
                let start = egui::pos2(rect.center().x - 96.0, rect.top() + 8.0);
                for (at, ch) in key.chars().enumerate() {
                    let pos =
                        start + egui::vec2((at % 15) as f32 * 13.0, (at / 15) as f32 * 24.0);
                    ui.painter().text(
                        pos,
                        egui::Align2::LEFT_TOP,
                        ch,
                        egui::FontId::monospace(18.0),
                        ui.visuals().strong_text_color(),
                    );
                }
                ui.colored_label(p.warning, "Anyone with this key can reset your password.");
                help(ui, "Re-enter the key and your current password within five minutes to activate it.");
                ("I saved the key", true)
            }
            Self::Confirm(pending, key, current) => {
                if pending.expired() {
                    return Action::Cancel;
                }
                help(ui, "This key will replace any previous recovery key for this vault.");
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
        if matches!(self, Self::Password(..) | Self::Confirm(..)) {
            help(ui, "Older backups still require their original credentials.");
        }
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 32.0),
            egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let submit = egui::Button::new(egui::RichText::new(title).color(p.accent_text))
                .fill(p.accent).rounding(9.0).min_size(egui::vec2(0.0, 30.0));
            if ui.add_enabled(ready, submit).clicked() {
                if matches!(self, Self::Reveal(_)) { Action::Hide } else { Action::Save }
            } else if crate::remote_desktop::ui_kit::secondary_button(ui, "Cancel", p).clicked() {
                Action::Cancel
            } else {
                Action::Wait
            }
        }).inner
    }

    fn commit(self, profile: &mut ProtectedStartup, home: &Path) -> Result<(), KeyChangeError> {
        match self {
            Self::Disable { use_pin: true, current, .. } => profile.disable_sign_in_with_pin(home, current.secret()),
            Self::Disable { use_pin: false, current, .. } => profile.set_convenience(home, current.secret(), ConvenienceMode::Automatic, None),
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
            if toggle && !require_sign_in {
                let has_pin = profile.has_pin();
                Ok(Form::Disable { has_pin, use_pin: has_pin, current: Default::default() })
            } else if toggle || startup {
                Ok(Form::Startup {
                    mode: if toggle { ConvenienceMode::Password } else { mode },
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
                    form.dialog(ctx, &self.palette())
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

#[test]
fn factor_dialogs_fit_short_screens_and_shrink_to_content() {
    let ctx = Context::default();
    let palette = crate::theme::ThemeMode::Dark.palette();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 480.0));
    for mut form in [
        Form::Startup { mode: ConvenienceMode::Pin, current: Default::default(), pin: Default::default(), repeat: Default::default() },
        Form::Password(Default::default(), Default::default()),
        Form::Disable { has_pin: true, use_pin: true, current: Default::default() },
    ] {
        for _ in 0..4 {
            let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
                let _ = form.dialog(ctx, &palette);
            });
        }
        let rect = ctx.memory(|m| m.area_rect(egui::Id::new("vault-factor-dialog"))).unwrap();
        assert!(screen.contains_rect(rect));
        if matches!(form, Form::Disable { .. }) {
            assert!(rect.height() < 300.0);
        }
    }
}
