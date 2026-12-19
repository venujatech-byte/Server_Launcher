//! An explicit, one-way application close, not an overlay or a logout
//! from remote machines. Never disturb a running job to satisfy a close.
use super::{AppSettingsStorage, LauncherApp, ScriptRunStatus, SettingsTab, TerminalCommandStatus};
use crate::{
    docker::jobs::LocalJobRetirement, remote::FILE_TRANSFERS,
    remote_desktop::session::ViewerRetirement,
};
use eframe::egui::{self, Context, ViewportCommand};
use launcher_core::{runtime_work, vault::ConvenienceMode};
use std::time::{Duration, Instant};

mod factors;
#[cfg(any(test, all(feature = "protected-startup-lab", debug_assertions)))]
pub(super) mod input_fixture;
pub(super) use factors::NewPassword;

#[derive(Default)]
pub(super) struct State {
    pub(super) dockerize_used: bool,
    pub(super) first_use: super::first_protection::Controls,
    edit: factors::Edit,
    retry: super::settings::BackupRetry,
    confirm_until: Option<Instant>,
    notice: Option<&'static str>,
    closing: Option<Instant>,
    #[cfg(all(feature = "protected-startup-lab", debug_assertions))]
    pub(super) complete: bool,
}

const BUSY: &str =
    "A task is busy or its exit is unconfirmed. Wait and retry, or check your tasks before quitting normally.";
const UNSAVED: &str = "The saved vault does not match this session. Check for unsaved changes or a storage error before closing.";

impl LauncherApp {
    pub(super) fn cold_close_controls(&mut self, ui: &mut egui::Ui) {
        let palette = self.palette();
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(crate::lucide::SHIELD).size(15.0).color(palette.success));
            ui.label(egui::RichText::new("Encrypted settings").size(14.0).strong().color(palette.text_primary));
        });
        let AppSettingsStorage::Protected(profile) = &self.settings_storage else {
            ui.label(super::PROTECTED_REOPEN);
            return;
        };
        if profile.config().is_none() {
            ui.label(super::PROTECTED_REOPEN);
            return;
        }
        let automatic = profile.convenience_mode() == ConvenienceMode::Automatic;
        ui.label(egui::RichText::new("Vault protection enabled").size(12.0).strong().color(palette.success));
        ui.label(egui::RichText::new(match profile.convenience_mode() {
            ConvenienceMode::Password => "Closing ends this session. You need your master password to reopen Server Launcher.",
            ConvenienceMode::Pin => "Closing ends this session. Reopen with your PIN on this device or your master password.",
            ConvenienceMode::Automatic => "Closing ends this session. Server Launcher opens automatically on this device.",
        }).size(11.5).color(palette.text_secondary));
        ui.label(egui::RichText::new(
            "Keep your master password safe. Losing it could make your settings unrecoverable.",
        ).size(11.0).color(palette.text_muted));
        if self
            .cold_close
            .confirm_until
            .is_some_and(|until| until > Instant::now())
        {
            ui.label("Exit now? Unsaved terminal input will be discarded. Independent programs and remote services will keep running.");
            ui.horizontal_wrapped(|ui| {
                if ui.button("Cancel").clicked() {
                    self.cold_close.confirm_until = None;
                }
                if ui
                    .button(if automatic {
                        "Confirm close"
                    } else {
                        "Confirm lock and close"
                    })
                    .clicked()
                {
                    self.cold_close.confirm_until = None;
                    self.cold_close.notice = self.begin_cold_close(ui.ctx()).err();
                }
            });
        } else {
            if crate::remote_desktop::ui_kit::secondary_button(ui, if automatic {
                    "Close session"
                } else {
                    "Lock and close"
                }, &palette).clicked()
            {
                self.cold_close.notice = None;
                self.cold_close.confirm_until = Some(Instant::now() + Duration::from_secs(30));
                ui.ctx().request_repaint_after(Duration::from_secs(30));
            }
            ui.add_space(6.0);
            ui.separator();
            self.factor_controls(ui);
        }
        if let Some(reason) = self.cold_close.notice {
            ui.colored_label(palette.warning, reason);
        }
    }

    fn editors_open(&self) -> bool {
        self.add_edit_modal.open
            || self.ssh_host_modal.open
            || self.script_modal.open
            || self.command_modal.open
            || self.sudo_modal.open
            || self.sudo_popup.open
            || self.systemd_modal.open
            || self.systemd_new_dropin_open
            || self.systemd_file_original != self.systemd_file_content
            || self.remote_start_server_modal.open
            || self.remote_reboot_modal.open
            || self.remote_shutdown_modal.open
            || self.adb_add_modal_open
    }

    fn commands_idle(&self) -> bool {
        self.remote_command_activity
            .try_lock()
            .is_ok_and(|activity| activity.values().all(|item| item.count == 0))
            && self.script_executions.values().all(|run| {
                run.status
                    .try_lock()
                    .is_ok_and(|status| *status != ScriptRunStatus::Running)
            })
            && std::iter::once(&self.local_terminal)
                .chain(self.remote_terminals.values())
                .all(|terminal| {
                    terminal
                        .status
                        .try_lock()
                        .is_ok_and(|status| !matches!(*status, TerminalCommandStatus::Running(_)))
                })
            && crate::scripts::local_owner().idle()
            && crate::commands::local_owner().idle()
    }

    /// All checks before the seal are passive. No automatic save, worker
    /// cancellation, speculative credential erase, or irreversible fencing.
    pub(super) fn idle_desktop(&mut self, ctx: &Context) -> Result<(), &'static str> {
        if self.close_confirm_open
            || self.close_confirmed
            || self.close_waiting_for_ssh_commands
            || self.editors_open()
            || !self.logs_window.idle_for_close()
        {
            return Err("Finish editing and close other dialogs and log windows first.");
        }
        if self
            .services
            .iter()
            .any(|service| !service.idle_for_close())
            || !self.commands_idle()
        {
            return Err("Stop running servers, scripts and commands before closing.");
        }
        if !self.desktop_sessions.idle_for_close() || !FILE_TRANSFERS.idle() {
            return Err("Close desktop viewers and finish file transfers before closing.");
        }
        if self.adb_mirror_active
            || !self.adb_scrcpy_children.is_empty()
            || !self.adb_tauri_opened.is_empty()
        {
            return Err("Android viewer exit is unconfirmed. Finish mirroring, then exit Server Launcher from the tray menu.");
        }
        if !self.apps_manager.idle_for_close()
            || !self
                .remote_apps_managers
                .values()
                .all(|apps| apps.idle_for_close())
            || !crate::updater::idle_for_close(ctx)
        {
            return Err("Finish installations, downloads and updates, then close the installer.");
        }
        if self.cold_close.dockerize_used
            || self.dockerize_review.is_some()
            || self.docker_page.cold_close_queue().is_none()
        {
            return Err("Docker or Dockerize was used in this session. Finish any jobs, exit Server Launcher from the tray menu, and reopen Settings → Security before opening Docker again.");
        }
        if !runtime_work::idle() {
            return Err(BUSY);
        }
        Ok(())
    }

    fn idle_profile(
        &mut self,
        ctx: &Context,
    ) -> Result<(&std::path::Path, &super::ProtectedStartup), &'static str> {
        self.idle_desktop(ctx)?;
        let AppSettingsStorage::Protected(profile) = &self.settings_storage else {
            return Err("This profile is not encrypted.");
        };
        let home = self
            .config_path
            .parent()
            .and_then(|profile| profile.parent())
            .ok_or(UNSAVED)?;
        if !profile.can_close(home, &self.build_config_snapshot(self.ssh_hosts.clone())) {
            return Err(UNSAVED);
        }
        Ok((home, profile))
    }

    pub(super) fn begin_cold_close(&mut self, ctx: &Context) -> Result<(), &'static str> {
        self.idle_profile(ctx)?;
        self.seal_desktop(ctx)
    }

    pub(super) fn seal_desktop(&mut self, ctx: &Context) -> Result<(), &'static str> {
        // No ordinary frame dispatch after this point. A last-minute new
        // desktop worker rejects the seal without changing admission.
        if !runtime_work::seal_if_idle() {
            return Err(BUSY);
        }
        self.cold_close.closing = Some(Instant::now());
        self.desktop_sessions.fence_for_lock();
        ctx.request_repaint();
        Ok(())
    }

    pub(super) fn closing_for_lock(&self) -> bool {
        self.cold_close.closing.is_some()
    }

    /// Poll each owner without waiting in the UI thread or signaling a
    /// process. Process teardown, not this frame, ends key ownership.
    pub(super) fn cold_close_frame(&mut self, ctx: &Context) -> bool {
        // Never dispatch workspace shortcuts (including Ctrl+A / Ctrl+X)
        // or persist settings while the key editor owns the frame.
        if self.factor_frame(ctx) {
            return true;
        }
        let Some(start) = self.cold_close.closing else {
            if self.cold_close.confirm_until.is_some()
                && (!self.settings_modal_open
                    || self.settings_active_tab != SettingsTab::Security
                    || !ctx.input(|i| i.focused))
            {
                self.cold_close.confirm_until = None;
            }
            return false;
        };
        let mut done = runtime_work::idle();
        for owner in [
            crate::scripts::local_owner(),
            crate::commands::local_owner(),
        ] {
            done &= owner.fence() && owner.wait(Duration::ZERO);
        }
        done &= FILE_TRANSFERS.fence() && FILE_TRANSFERS.wait(Duration::ZERO);
        done &= self.desktop_sessions.lock_retirement() == ViewerRetirement::Complete;
        done &= self.docker_page.cold_close_queue().is_some_and(|queue| {
            queue.fence_local_runner();
            queue.local_runner_retirement() == LocalJobRetirement::Complete
        });
        #[cfg(all(feature = "protected-startup-lab", debug_assertions))]
        {
            self.cold_close.complete = done;
        }
        let first_use = self.cold_close.first_use.pending();
        if done {
            self.cold_close.first_use.certify_exit();
        }
        let overdue = start.elapsed() >= Duration::from_secs(4);
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                if done {
                    ui.label("Closing Server Launcher…");
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                } else if overdue {
                    ui.label(if first_use {
                        "Could not confirm shutdown. Protection was not started."
                    } else {
                        "Could not confirm shutdown. The session is not locked."
                    });
                    ui.label("Check your tasks before using the desktop’s normal close action.");
                } else {
                    ui.label("Waiting for background tasks to finish…");
                    if ctx.input(|i| i.viewport().close_requested()) {
                        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                    }
                }
            });
        });
        if !done {
            ctx.request_repaint_after(Duration::from_millis(if overdue { 500 } else { 50 }));
        }
        true
    }
}
