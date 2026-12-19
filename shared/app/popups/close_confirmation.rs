impl LauncherApp {
    fn show_close_confirmation(&mut self, ctx: &Context, frame: &eframe::Frame, any_running: bool) {
        self.tray.initialize(ctx, frame);
        let mut tray_exit = false;
        while let Some(action) = self.tray.next() {
            self.tray.show(ctx);
            tray_exit |= action == tray::Action::Exit;
        }
        if self.tray.hidden && ctx.input(|i| i.focused && i.viewport().minimized != Some(true)) {
            self.tray.hidden = false;
        }

        let close_requested = tray_exit || ctx.input(|i| i.viewport().close_requested());
        if !close_requested && !self.close_confirm_open && !self.close_waiting_for_ssh_commands {
            if self.tray.hidden {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
            return;
        }

        let terminals = std::iter::once(&self.local_terminal)
            .chain(self.remote_terminals.values())
            .filter(|terminal| terminal.status.try_lock().map_or(true, |status| matches!(*status, TerminalCommandStatus::Running(_))))
            .count();
        let scripts = self.script_executions.values()
            .filter(|run| run.status.try_lock().map_or(true, |status| *status == ScriptRunStatus::Running))
            .count();
        let ssh = self.remote_command_activity.try_lock().map_or(true, |activity| activity.values().any(|item| item.count > 0))
            || self.remote_services_in_flight.try_lock().map_or(true, |tasks| !tasks.is_empty())
            || self.systemd_actions_in_flight.try_lock().map_or(true, |tasks| !tasks.is_empty());
        let mut tasks = Vec::new();
        if terminals > 0 { tasks.push(format!("{terminals} active terminal session(s)")); }
        if scripts > 0 { tasks.push(format!("{scripts} running script(s)")); }
        #[cfg(target_os = "linux")]
        if (terminals == 0 && !crate::commands::local_owner().idle()) || (scripts == 0 && !crate::scripts::local_owner().idle()) {
            tasks.push("Background command or script completion is pending".into());
        }
        if ssh { tasks.push("SSH commands or remote service operations".into()); }
        if self.docker_page.has_active_jobs() { tasks.push("Docker jobs".into()); }
        if !crate::remote::FILE_TRANSFERS.idle() { tasks.push("File transfers".into()); }
        if self.apps_manager.task_running || self.remote_apps_managers.values().any(|apps| apps.task_running) {
            tasks.push("App installations or downloads".into());
        }
        let viewers_open = self.desktop_sessions.has_open_windows();
        let logs_open = !self.logs_window.idle_for_close();
        if !self.desktop_sessions.idle_for_close() { tasks.push("Remote desktop sessions".into()); }
        if logs_open { tasks.push("Logs window".into()); }
        let can_exit = !viewers_open && !logs_open;
        let active = any_running || !tasks.is_empty();

        if !self.close_confirmed && close_requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            match close_route(active || self.close_confirm_open, tray_exit || crate::updater::exit_pending(), self.tray.available()) {
                CloseRoute::Confirm => self.close_confirm_open = true,
                CloseRoute::Exit => {
                    self.close_confirmed = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                CloseRoute::Background => self.tray.hide(ctx),
            }
        }

        if self.close_confirm_open {
            let running_info: Vec<_> = self.services.iter()
                .filter(|s| s.state == ServiceState::Running || s.state == ServiceState::Starting || s.restart_at.is_some())
                .map(|s| (s.config.name.clone(), (s.config.port > 0).then_some(s.config.port), s.pid))
                .collect();
            let palette = self.palette();
            let choice = render_close_confirmation_modal(ctx, &mut self.close_confirm_open, &running_info, &tasks, self.tray.available(), can_exit, &palette);
            match choice {
                CloseConfirmChoice::Background => {
                    crate::updater::cancel_install(ctx);
                    self.tray.hide(ctx);
                }
                CloseConfirmChoice::StopAndExit | CloseConfirmChoice::KeepRunningAndExit => {
                    if !can_exit { self.tray.hide(ctx); return; }
                    self.cancel_all_remote_commands();
                    self.close_confirmed = true;
                    self.close_confirm_open = false;
                    if choice == CloseConfirmChoice::StopAndExit { self.stop_all(); }
                    self.close_waiting_for_ssh_commands = self.remote_commands_active();
                    if !self.close_waiting_for_ssh_commands {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                CloseConfirmChoice::Cancel => {
                    crate::updater::cancel_install(ctx);
                    self.close_confirm_open = false;
                }
                CloseConfirmChoice::None => {}
            }
        }

        if self.close_waiting_for_ssh_commands {
            if self.remote_commands_active() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            } else {
                self.close_waiting_for_ssh_commands = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if self.tray.hidden {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}


#[derive(Debug, PartialEq, Eq)]
enum CloseRoute {
    Confirm,
    Exit,
    Background,
}

fn close_route(active: bool, explicit_exit: bool, tray_available: bool) -> CloseRoute {
    if active || (!explicit_exit && !tray_available) {
        CloseRoute::Confirm
    } else if explicit_exit {
        CloseRoute::Exit
    } else {
        CloseRoute::Background
    }
}

#[cfg(test)]
#[test]
fn ordinary_close_keeps_tasks_alive_and_explicit_exit_remains_available() {
    assert_eq!(close_route(true, false, true), CloseRoute::Confirm);
    assert_eq!(close_route(true, true, true), CloseRoute::Confirm);
    assert_eq!(close_route(false, false, true), CloseRoute::Background);
    assert_eq!(close_route(false, false, false), CloseRoute::Confirm);
    assert_eq!(close_route(false, true, true), CloseRoute::Exit);
}
