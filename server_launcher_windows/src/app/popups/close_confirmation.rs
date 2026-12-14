impl LauncherApp {
    fn show_close_confirmation(&mut self, ctx: &Context, any_running: bool) {
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.close_confirmed {
                // User already approved exit - let egui close
            } else if any_running || self.close_confirm_open {
                // Block close and show dialog
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.close_confirm_open = true;
            } else if self.remote_commands_active() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.close_confirmed = true;
                self.close_waiting_for_ssh_commands = true;
                self.cancel_all_remote_commands();
            } else {
                // No in-app SSH child needs cleanup before the window closes.
            }
        }

        if self.close_confirm_open {
            let running_info: Vec<(String, Option<u16>, Option<u32>)> = self
                .services
                .iter()
                .filter(|s| s.state == ServiceState::Running || s.state == ServiceState::Starting)
                .map(|s| {
                    (
                        s.config.name.clone(),
                        if s.config.port > 0 {
                            Some(s.config.port)
                        } else {
                            None
                        },
                        s.pid,
                    )
                })
                .collect();
            let p = self.palette();
            let choice = render_close_confirmation_modal(
                ctx,
                &mut self.close_confirm_open,
                &running_info,
                &p,
            );
            match choice {
                CloseConfirmChoice::StopAndExit => {
                    self.cancel_all_remote_commands();
                    self.close_confirmed = true;
                    self.close_confirm_open = false;
                    self.stop_all();
                    self.close_waiting_for_ssh_commands = self.remote_commands_active();
                    if !self.close_waiting_for_ssh_commands {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                CloseConfirmChoice::KeepRunningAndExit => {
                    self.cancel_all_remote_commands();
                    self.close_confirmed = true;
                    self.close_confirm_open = false;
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
    }
}
